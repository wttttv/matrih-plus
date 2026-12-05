<script setup>
import TaskLaunchWarnings from "./TaskLaunchWarnings.vue"
import {hookWait, copyParameters, copySchedule, creationSummary} from './taskPresentation'
import CommentCompose from './CommentCompose.vue'
import { targetApp } from './warmupPlatforms.js'
import { computed, onMounted, onBeforeUnmount, reactive, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { applyCopyProfile, applyProfile, applySlotProfile, encodeProfile, groupProfile } from './warmupProfile.js'
const emit = defineEmits(['plan-loaded','copied','tasks','devices','scripts'])
const legacyDetails=ref(null)
const props = defineProps({ initialPlan:Object, initialTask:Object, phones: { type: Array, required: true } })
const platformPackages = { instagram: 'com.instagram.android', threads: 'com.instagram.barcelona' }
const platformNames = { instagram: 'Instagram', threads: 'Threads' }
const configuredPlatform = targetApp()
const enabledPlatforms = Object.keys(platformPackages).filter((p) => !configuredPlatform || configuredPlatform === 'all' || p === configuredPlatform)
const defaultPlatform = enabledPlatforms[0] || 'instagram'
const defaults = {
  platform: defaultPlatform,
  repost_probable: 0,
  generate_by_chatgpt: false,
  chatgpt_settings: {
    url: 'https://api.openai.com/v1/chat/completions',
    api_key: '',
    model: 'gpt-4o-mini',
    system_prompt:
      'Generate a casual, relevant comment for this TikTok post. Keep it under 50 characters, use emojis, and make it sound natural and engaging.',
  },
  package: platformPackages[defaultPlatform],
  dialog_wait_time: 0,
  language: '',
  scheduled: false,
  scheduledTime: '09:00',
  view_min: 30,
  view_max: 60,
  minutes_min: 20,
  minutes_max: 20,
  like: 50,
  follow: 50,
  save: 50,
  comment: 50,
  browse: 'for_you',
  topic: '#fyp #foryou #viral',
  messages: 'Great video!\nLove this content!\nAwesome!',
  sequential: false,
  reply: false,
  emoji: false,
}
const launchDefaults = {
  selectedPlatform: defaultPlatform,
  rpc_adb_enabled: false,
  rotate_proxy: false,
  enable_multi_account: false,
  switch_account_method: 'profile',
  officialPackagesByPlatform: { instagram: [platformPackages.instagram], threads: [platformPackages.threads] },
  clonePackagePrefixByPlatform: { instagram: '', threads: '' },
  task_interval: [0, 0],
  before_task_script_id: null,
  before_task_wait_secs: 0,
  before_task_continue_on_error: false,
}
const launch = reactive(structuredClone(launchDefaults))
const scripts = ref([])
const settings = reactive(structuredClone(defaults))
const configSource = ref('custom')
const editingGroup = ref(false)
const groups = ref([])
const groupId = ref(0)
const groupReady = ref(false)
const assignedDevices = ref([])
const primaryGroups = ref({})
const groupAuto = ref(false)
const groupTimes = ref('')
const allPlans = ref([])
function setPlans(rows) {
  allPlans.value = rows || []
  plans.value = allPlans.value.filter((p) => p.id > 0)
}
function assignedGroup(id) {
  return primaryGroups.value[id] || 0
}
const groupDefaults = {
  ...structuredClone(launchDefaults),
  enable_multi_account: true,
  officialPackagesByPlatform: { instagram: [], threads: [] },
  ...defaults,
  view_min: 10,
  view_max: 90,
  minutes_min: 5,
  minutes_max: 5,
  messages: '',
  topic: '',
  chatgpt_settings: {
    ...defaults.chatgpt_settings,
    system_prompt:
      'Write a short, natural comment that responds to the supplied post caption. Keep it relevant and under 100 characters.',
  },
}
const groupForm = reactive(structuredClone(groupDefaults))
const newPlan = () => ({
  id: null,
  name: '',
  description: '',
  enabled: true,
  days: [1, 2, 3, 4, 5],
  devices: [],
  slots: [],
})
const plans = ref([])
const plan = ref(newPlan())
const slotIndex = ref(null)
const week = ['pn', 'Watt', 'Sir', 'Wh', 'Pt', 'SB', 's']
function removeSlot(i) {
  slotIndex.value = null
  plan.value.slots.splice(i, 1)
}
function addSlot() {
  const config = {
    ...structuredClone(defaults),
    ...structuredClone(launchDefaults),
  }
  config.initial_delay_min = 0
  config.initial_delay_max = 0
  config.chatgpt_settings.system_prompt = ''
  plan.value.slots.push({ time: '09:00', config })
}
watch(()=>props.initialPlan,p=>{if(p && profileReady.value){editPlan(p);if(legacyDetails.value){legacyDetails.value.open=true;legacyDetails.value.scrollIntoView()}emit('plan-loaded')}})
function editPlan(saved) {
  plan.value = JSON.parse(JSON.stringify(saved || newPlan()))
  for (const slot of plan.value.slots) {
    const conf = { ...structuredClone(defaults), ...slot.config }
    if (typeof slot.config.comment === 'string') conf.comment = defaults.comment
    applySlotProfile(conf, slot.config)
    if (!enabledPlatforms.includes(conf.platform)) conf.platform = defaultPlatform
    conf.package = slot.config.package || platformPackages[conf.platform]
    slot.config = {
      ...structuredClone(launchDefaults),
      platform: 'instagram', repost_probable: 0, ...conf,
      task_interval: [conf.min_interval ?? 0, conf.max_interval ?? 0],
      before_task_script_id: conf.before_task_custom_script_id ?? null,
      officialPackagesByPlatform: {
        ...launchDefaults.officialPackagesByPlatform,
        [conf.platform || 'instagram']: conf.official_packages || [platformPackages[conf.platform || 'instagram']],
      },
      clonePackagePrefixByPlatform: {
        ...launchDefaults.clonePackagePrefixByPlatform,
        [conf.platform || 'instagram']: conf.clone_package_prefix || '',
      },
    }
  }
  slotIndex.value = null
}
async function savePlan() {
  try {
    await invoke('save_warmup_plan', {
      plan: {
        ...plan.value,
        slots: plan.value.slots.map((slot) => {
          const config = { ...slot.config, ...launchArgs(slot.config), _source: 'slot' }
          if (config.platform === 'threads') {
            for (const key of ['before_task_script_id','before_task_custom_script_id','before_task_wait_secs','before_task_continue_on_error'])
              delete config[key]
          }
          return { ...slot, config }
        }),
      },
    })
    setPlans(await invoke('list_warmup_plans'))
    editPlan()
  } catch (e) {
    error.value = String(e)
  }
}
const launcher = computed(() =>
  slotIndex.value !== null
    ? plan.value.slots[slotIndex.value].config
    : editingGroup.value
      ? groupForm
      : launch,
)
const fields = computed(() =>
  slotIndex.value !== null
    ? plan.value.slots[slotIndex.value].config
    : editingGroup.value
      ? groupForm
      : settings,
)
let groupLoad = 0
async function loadGroup() {
  const version = ++groupLoad
  groupReady.value = false
  const saved = groupProfile(await invoke('load_warmup_profile', { group: groupId.value }), groups.value.find(g => g.id === groupId.value))
  if (version !== groupLoad) return
  Object.assign(groupForm, structuredClone(groupDefaults), { platform: settings.platform, package: platformPackages[settings.platform] })
  applyProfile(groupForm, saved)
  const groupPlatform = groups.value.find(g => g.id === groupId.value)?.platform || groupForm.platform
  groupForm.platform = enabledPlatforms.includes(groupPlatform) ? groupPlatform : defaultPlatform
  groupForm.package = platformPackages[groupForm.platform]
  if (saved) {
    for (const key of [
      'enable_multi_account',
      'switch_account_method',
      'rotate_proxy',
      'before_task_continue_on_error',
      'before_task_wait_secs',
    ])
      if (saved[key] != null) groupForm[key] = saved[key]
    groupForm.before_task_script_id = saved.before_task_custom_script_id ?? null
    groupForm.task_interval = [saved.min_interval ?? 0, saved.max_interval ?? 0]
    groupForm.officialPackagesByPlatform = {
      ...groupDefaults.officialPackagesByPlatform,
      [groupForm.platform]: saved.official_packages || [],
    }
    groupForm.clonePackagePrefixByPlatform = {
      ...groupDefaults.clonePackagePrefixByPlatform,
      [groupForm.platform]: saved.clone_package_prefix || '',
    }
  }
  if (!groupForm.officialPackagesByPlatform[groupForm.platform]?.length)
    groupForm.officialPackagesByPlatform[groupForm.platform] = [groupForm.package]
  const routine = allPlans.value.find((p) => p.id === -1 - groupId.value)
  assignedDevices.value = [...(routine?.devices || [])]
  groupAuto.value = !!saved?.auto_train
  groupTimes.value = saved?.train_start_time || ''
  groupReady.value = true
}
function launchArgs(form, platform = form.platform || settings.platform) {
  return {
    enable_multi_account: form.enable_multi_account,
    rotate_proxy: !!form.rotate_proxy,
    switch_account_method: form.switch_account_method,
    official_packages: form.officialPackagesByPlatform[platform],
    clone_package_prefix: form.clonePackagePrefixByPlatform[platform],
    min_interval: form.task_interval[0],
    max_interval: form.task_interval[1],
    before_task_custom_script_id: form.before_task_script_id,
    before_task_wait_secs: form.before_task_wait_secs,
    before_task_continue_on_error: form.before_task_continue_on_error,
  }
}
async function makePrimary(serial) {
  try {
    await invoke('warmup_set_primary_group', { serial, group: groupId.value })
    primaryGroups.value = await invoke('warmup_primary_groups')
  } catch (e) {
    error.value = String(e)
  }
}
async function saveGroup() {
  try {
    const times = groupTimes.value
      .split(',')
      .map((t) => t.trim())
      .filter(Boolean)
    if (times.some((t) => !/^([01]\d|2[0-3]):[0-5]\d$/.test(t)))
      throw Error('Specify the time in the format ChCh:MM through a comma')
    const routine = {
      id: -1 - groupId.value,
      name: 'Autowarming of the group ' + groupId.value,
      description: '',
      enabled: groupAuto.value,
      days: [1, 2, 3, 4, 5, 6, 7],
      devices: assignedDevices.value,
      slots: times.map((time) => ({
        time,
        config: { ...groupForm, ...launchArgs(groupForm) },
      })),
    }
    await invoke('save_warmup_plan', { plan: routine })
    primaryGroups.value = (await invoke('warmup_primary_groups')) || {}
    await invoke('save_warmup_profile', {
      group: groupId.value,
      changes: {
        ...encodeProfile(groupForm),
        ...launchArgs(groupForm),
        auto_train: Number(groupAuto.value),
        train_start_time: times.join(','),
      },
    })
    setPlans(await invoke('list_warmup_plans'))
    editingGroup.value = false
  } catch (e) {
    error.value = String(e)
  }
}
watch(groupId, () =>
  loadGroup().catch((e) => {
    error.value = String(e)
  }),
)
try {
  const saved = JSON.parse(localStorage.getItem('warmup.settings'))
  for (const key of Object.keys(defaults))
    if (saved?.[key] != null && typeof saved[key] === typeof defaults[key])
      settings[key] = saved[key]
} catch {}
const profileReady = ref(false)
let saveTimer
let pendingSave = Promise.resolve()
function persistProfile(form) {
  clearTimeout(saveTimer)
  const changes = { ...encodeProfile(form), settings: configSource.value }
  delete changes.platform
  pendingSave = pendingSave
    .catch(() => {})
    .then(() => invoke('save_warmup_profile', { changes }))
  return pendingSave
}
watch([settings, configSource], () => {
  if (!profileReady.value) return
  clearTimeout(saveTimer)
  saveTimer = setTimeout(
    () =>
      persistProfile(settings).catch((e) => {
        error.value = String(e)
      }),
    400,
  )
})
watch(() => settings.platform, platform => { launch.selectedPlatform = platform })
let launchTimer
watch(launch, () => {
  if (!profileReady.value) return
  clearTimeout(launchTimer)
  launchTimer = setTimeout(
    () =>
      invoke('save_launch_options', { changes: { ...launch } }).catch((e) => {
        error.value = String(e)
      }),
    400,
  )
})
const completionResult = ref('')
const testingCompletion = ref(false)
async function testCompletion() {
  testingCompletion.value = true
  completionResult.value = ''
  try {
    completionResult.value = await invoke('warmup_completion_test', {
      config: { ...fields.value.chatgpt_settings },
    })
  } catch (e) {
    completionResult.value = String(e)
  } finally {
    testingCompletion.value = false
  }
}
const closeApp = ref(true)
const preferenceBusy = ref(true)
async function setCloseApp(event) {
  const enabled = event.target.checked
  preferenceBusy.value = true
  try {
    await invoke('set_task_close_app', { enabled })
    closeApp.value = enabled
  } catch (e) {
    event.target.checked = closeApp.value
    error.value = String(e)
  } finally {
    preferenceBusy.value = false
  }
}
const scheduledDate = ref('')
function effectiveDate() {
  if (scheduledDate.value) return scheduledDate.value
  const date = new Date()
  const [hours, minutes] = settings.scheduledTime.split(':').map(Number)
  if (hours * 60 + minutes <= date.getHours() * 60 + date.getMinutes())
    date.setDate(date.getDate() + 1)
  return [
    date.getFullYear(),
    String(date.getMonth() + 1).padStart(2, '0'),
    String(date.getDate()).padStart(2, '0'),
  ].join('-')
}
const extraDevices = ref([])
const serial = ref(''),
  confirmation = ref(null),
  active = reactive({}),
  messages = ref([]),
  error = ref(''),
  issuing = ref(false)
const online = computed(() => props.phones.filter((p) => p.state === 'device'))
const phone = computed(() =>
  online.value.find((p) => p.serial === serial.value),
)
watch(
  online,
  (list) => {
    if (!list.some((p) => p.serial === serial.value))
      serial.value = list.length === 1 ? list[0].serial : ''
  },
  { immediate: true },
)
watch(serial, (id) => {
  if (!editingGroup.value) groupId.value = assignedGroup(id)
})
function log({ serial, message }) {
  messages.value = [
    ...messages.value.slice(-199),
    { serial, message, time: new Date().toLocaleTimeString('en-US') },
  ]
}
async function profilesFor(serials, start) {
  const profiles = {}
  const errors = []
  const grouped = configSource.value === 'group'
  const owners = grouped ? (await invoke('warmup_primary_groups')) || {} : {}
  for (const id of serials) {
    let form = settings
    if (grouped) {
      const group = owners[id]
      if (!(group > 0)) {
        errors.push(id + ' · device_has_no_group')
        continue
      }
      const profile = await invoke('load_warmup_profile', { group }).catch(
        () => null,
      )
      if (!profile || !Object.keys(profile).length) {
        errors.push(id + ' · group_config_unavailable')
        continue
      }
      form = structuredClone(groupDefaults)
      applyProfile(form, groupProfile(profile,groups.value.find(g => g.id === group)))
    }
    profiles[id] = {
      settings_group_id: grouped ? owners[id] : null,
      ...form,
      chatgpt_settings: { ...form.chatgpt_settings },
      ...launchArgs(launch, settings.platform),
      platform: settings.platform,
      close_app: closeApp.value,
      start_at: start,
    }
  }
  return { profiles, errors }
}
let warmupRevision=0
watch([settings,launch,configSource,groupId,groupForm,closeApp,scheduledDate,serial,extraDevices],()=>{warmupRevision++},{deep:true,flush:"sync"})
const launchWarnings=ref(null)
async function review() {
  if (!phone.value) return
  const start = settings.scheduled
    ? Date.parse(effectiveDate() + 'T' + settings.scheduledTime) / 1000
    : null
  if (
    settings.scheduled &&
    (!Number.isFinite(start) || start <= Date.now() / 1000)
  ) {
    error.value = 'Choose the future time'
    return
  }
  error.value = ''
  const serials = [...new Set([serial.value, ...extraDevices.value])]
  try {
    if(!await launchWarnings.value.check({serials, platform:settings.platform,multi:launch.enable_multi_account,
      packages:launch.officialPackagesByPlatform[settings.platform],prefix:launch.clonePackagePrefixByPlatform[settings.platform],
      min_interval:launch.task_interval[0],max_interval:launch.task_interval[1]},
      {...launchArgs(launch,settings.platform),close_app:closeApp.value}))return
    await persistProfile(settings)
    await invoke('save_launch_options', { changes: { ...launch } })
  } catch (e) {
    error.value = String(e)
    return
  }

  let resolved
  try {
    resolved = await profilesFor(serials, start)
  } catch (e) {
    error.value = String(e)
    return
  }
  if (resolved.errors.length) error.value = resolved.errors.join(', ')
  const eligible = serials.filter((id) => resolved.profiles[id])
  if (!eligible.length) return
  const context = {
    serials: eligible,
    start_at: start,
    min_interval: launch.task_interval[0],
    max_interval: launch.task_interval[1],
    platform: settings.platform,
    packages: launch.officialPackagesByPlatform[settings.platform] || [],
    prefix: launch.clonePackagePrefixByPlatform[settings.platform] || '',
    multi: launch.enable_multi_account,
  }
  let targets
  try {
    targets = await invoke('preview_warmup_assignment', { context })
  } catch (e) {
    error.value = String(e)
    return
  }
  if (!targets?.length) {
    error.value = 'No suitable accounts or packages for selected devices'
    return
  }
  confirmation.value = {
    context,
    targets,
    serial: serial.value,
    model: phone.value.model,
    serials,
    fingerprint: JSON.stringify([
      settings,
      groupForm,
      launch,
      configSource.value,
      serial.value,
      extraDevices.value,
      closeApp.value,
      start,
    ]),
    blockingErrors: resolved.errors,
    profiles: resolved.profiles,
    settings: resolved.profiles[eligible[0]],
  }
}
async function start() {
  const request = confirmation.value
  if (!request || request.blockingErrors.length || issuing.value) return
  confirmation.value = null
  const start = settings.scheduled
    ? Date.parse(effectiveDate() + 'T' + settings.scheduledTime) / 1000
    : null
  if (
    request.fingerprint !==
    JSON.stringify([
      settings,
      groupForm,
      launch,
      configSource.value,
      serial.value,
      extraDevices.value,
      closeApp.value,
      start,
    ])
  ) {
    error.value = 'Settings have changed. Prepare to launch again.'
    return
  }
  if (
    request.serials.every((id) => !online.value.some((p) => p.serial === id))
  ) {
    error.value = 'The device went offline'
    return
  }
  issuing.value = true
  error.value = ''
  active[request.serial] = true
  try {
    await persistProfile(settings)
    await invoke('save_launch_options', { changes: { ...launch } })
    const resolved = await profilesFor(request.serials, start)
    if (
      resolved.errors.length ||
      JSON.stringify(resolved.profiles) !== JSON.stringify(request.profiles)
    )
      throw Error(
        'The group\'s purpose or settings have changed. Prepare to launch again.',
      )
    const requests = []
    for (const target of request.targets) {
      const config = resolved.profiles[target.serial]
      requests.push({
        target,
        group: config.settings_group_id,
        settings: {
          ...config,
          package: target.package || platformPackages[config.platform],
          username: target.username,
        },
      })
    }
    const issues = await invoke('create_warmup_assignment', {
      context: request.context,
      requests,
    })
    const failures = Array.isArray(issues) ? issues : issues?.errors || []
    if (failures.length || issues?.ids?.length === 0) error.value = Array.isArray(issues) ? issues.join('\n') : creationSummary(issues, props.phones)
    await refreshTasks()
    if(copyingTask && !failures.length && issues?.ids?.length !== 0){copyingTask=false;emit('tasks')}
  } catch (e) {
    delete active[request.serial]
    error.value = String(e)
  } finally {
    issuing.value = false
  }
}
async function stop(id) {
  try {
    await invoke('warmup_stop', { serial: id })
  } catch (e) {
    error.value = String(e)
  }
}
const queueOptions = reactive({
  auto_retry: false,
  max_retry_count: 3,
  random_order: false,
  auto_pause_blocked: false,
})
async function saveQueueOptions() {
  try {
    await invoke('set_warmup_queue_options', { options: { ...queueOptions } })
  } catch (e) {
    error.value = String(e)
  }
}
const tasks = ref([])
const logTask = ref(null)
const taskLines = ref([])
let logRequest = 0
async function readLog() {
  const taskId = logTask.value
  if (taskId === null) return
  const request = ++logRequest
  let page
  do {
    page = (await invoke('warmup_task_log', {taskId, sinceId: taskLines.value.at(-1)?.id || 0})) || []
    if (request !== logRequest || taskId !== logTask.value) return
    taskLines.value.push(...page)
  } while (page.length === 200)
}
async function showLog(id) {
  ++logRequest
  logTask.value = logTask.value === id ? null : id
  taskLines.value = []
  try { await readLog() } catch (e) { error.value = String(e) }
}
async function refreshTasks() {
  tasks.value = ((await invoke('list_warmup_tasks')) || []).filter(t => t.script !== 'post')
  await readLog()
}
async function retryTask(id) {
  try {
    if (id === null) await invoke('retry_all_warmup_tasks')
    else await invoke('retry_warmup_task', { id })
    await refreshTasks()
  } catch (e) {
    error.value = String(e)
  }
}
async function cancelTask(id) {
  try {
    await invoke('cancel_warmup_task', { id })
    await refreshTasks()
  } catch (e) {
    error.value = String(e)
  }
}
let copyingTask=false
async function duplicateTask(task) {
  copyingTask=true
  try {
    const previous = await copyParameters(invoke,task)
    for (const key of Object.keys(defaults)) {
      if (key==='comment' && typeof previous.comment==='string')continue
      if (key!=='chatgpt_settings' && previous[key] !== undefined) settings[key] = previous[key]
    }
    applyCopyProfile(settings,previous)
    settings.platform = task.platform || previous.selectedPlatform || settings.platform
    if (!enabledPlatforms.includes(settings.platform)) { settings.platform = defaultPlatform; settings.package = platformPackages[defaultPlatform] }
    for (const key of ['enable_multi_account','switch_account_method','rotate_proxy'])
      if (previous[key] != null) launch[key] = previous[key]
    if ('before_task_custom_script_id' in previous) {
      launch.before_task_script_id=previous.before_task_custom_script_id
      launch.before_task_wait_secs=hookWait(previous.before_task_wait_secs)
      launch.before_task_continue_on_error=!!previous.before_task_continue_on_error
    }
    if ('min_interval' in previous || 'max_interval' in previous)
      launch.task_interval = [previous.min_interval ?? 0, previous.max_interval ?? 0]
    {
      if (Array.isArray(previous.official_packages)) launch.officialPackagesByPlatform[settings.platform] = [...previous.official_packages]
      if ('clone_package_prefix' in previous) launch.clonePackagePrefixByPlatform[settings.platform] = previous.clone_package_prefix || ''
    }
    if (['group','custom'].includes(previous.settings)) configSource.value=previous.settings
    if(task.serial){
      const real=task.serial.trim(),known=props.phones.find(p=>p.real_serial===real || p.serial===real)
      serial.value=known?known.serial:props.phones.length?'':real
      extraDevices.value=[]
    }
    if (previous.close_app !== undefined) closeApp.value = previous.close_app
    if (typeof previous.start_time === 'string') {
      const schedule=copySchedule(previous.start_time)
      settings.scheduled=schedule.scheduled
      if(schedule.date)scheduledDate.value=schedule.date
      if(schedule.time)settings.scheduledTime=schedule.time
    } else if (previous.start_at) {
      // Старый снимок хранит только фактический момент выдачи.
      settings.scheduled = previous.start_at * 1000 > Date.now()
      const date = new Date(previous.start_at * 1000)
      settings.scheduledTime = date.toTimeString().slice(0, 5)
      scheduledDate.value = [
        date.getFullYear(),
        String(date.getMonth() + 1).padStart(2, '0'),
        String(date.getDate()).padStart(2, '0'),
      ].join('-')
    }
  } catch (e) {
    error.value = String(e)
  }
}
const stateLabel = {
  pending: 'Waiting',
  running: 'Running',
  completed: 'Completed',
  cancelled: 'Cancelled',
  cancelling: 'It\'s stopping',
  failed: 'Failed',
}
let queueTimer
const listeners = []
onMounted(async () => {
  try {
    const profile = await invoke('load_warmup_profile')
    applyProfile(settings, profile, true)
    if (!enabledPlatforms.includes(settings.platform)) { settings.platform = defaultPlatform; settings.package = platformPackages[defaultPlatform] }
    scripts.value = (await invoke('list_warmup_scripts')) || []
    const previousLaunch = await invoke('load_launch_options')
    primaryGroups.value = (await invoke('warmup_primary_groups')) || {}
    for (const key of Object.keys(launchDefaults))
      if (previousLaunch?.[key] !== undefined) {
        launch[key] = key.endsWith('ByPlatform')
          ? { ...launchDefaults[key], ...previousLaunch[key] }
          : previousLaunch[key]
      }
    settings.platform = enabledPlatforms.includes(previousLaunch?.selectedPlatform) ? previousLaunch.selectedPlatform : settings.platform
    settings.package = platformPackages[settings.platform]
    configSource.value = profile?.settings === 'group' ? 'group' : 'custom'
    groups.value = (await invoke('material_groups')) || []
    setPlans(await invoke('list_warmup_plans'))
    groupId.value = assignedGroup(serial.value)
    await loadGroup()
    Object.assign(queueOptions, await invoke('warmup_queue_options'))
    profileReady.value = true
    closeApp.value = await invoke('task_close_app')
    if(props.initialPlan){editPlan(props.initialPlan);if(legacyDetails.value){legacyDetails.value.open=true;legacyDetails.value.scrollIntoView()}emit('plan-loaded')}
    if(props.initialTask){await duplicateTask(props.initialTask);emit('copied')}
  } catch (e) {
    error.value = String(e)
  } finally {
    preferenceBusy.value = false
  }
  listeners.push(await listen('custom_scripts_updated', async () => { scripts.value = (await invoke('list_warmup_scripts').catch(() => [])) || [] }))
  listeners.push(await listen('warmup_progress', (e) => log(e.payload)))
  listeners.push(
    await listen('warmup_finished', (e) => {
      log(e.payload)
      delete active[e.payload.serial]
      refreshTasks().catch((e) => {
        error.value = String(e)
      })
    }),
  )
  try {
    await refreshTasks()
    queueTimer = setInterval(
      () =>
        refreshTasks().catch((e) => {
          error.value = String(e)
        }),
      2000,
    )
    for (const id of await invoke('warmup_active')) active[id] = true
  } catch (e) {
    error.value = String(e)
  }
})
watch(()=>props.initialTask,async row=>{if(row && profileReady.value){await duplicateTask(row);emit('copied')}})
onBeforeUnmount(() => {
  clearInterval(queueTimer)
  listeners.forEach((off) => off())
})
</script>
<template>
  <section class="warmup">
    <TaskLaunchWarnings :version="()=>warmupRevision" ref="launchWarnings" :phones="phones" @devices="emit('devices')" @notice="error=$event" />
    <h1>Account warm-up {{ platformNames[fields.platform] }}</h1>
    <label>Warm-up platform<select v-model="fields.platform" @change="fields.package = platformPackages[fields.platform]">
      <option v-for="platform in enabledPlatforms" :key="platform" :value="platform">{{ platformNames[platform] }}</option>
    </select></label>
    <details>
      <summary>Custom scripts</summary>
      <label
        ><span
          ><input type="checkbox" v-model="launch.rpc_adb_enabled" /> Allow ADB scripts for the selected device</span
        ></label
      >
      <button @click="emit('scripts')">Manage scripts</button>
    </details>
    <details>
      <summary>queue parameters</summary>
      <label
        ><span
          ><input
            type="checkbox"
            v-model="queueOptions.auto_retry"
            @change="saveQueueOptions"
          />
          Repeat tasks after an error</span
        ></label
      >
      <label
        >Maximum attempts<input
          type="number"
          min="0"
          v-model.number="queueOptions.max_retry_count"
          @change="saveQueueOptions"
      /></label>
      <label
        ><span
          ><input
            type="checkbox"
            v-model="queueOptions.random_order"
            @change="saveQueueOptions"
          />
          Random order of tasks</span
        ></label
      >
      <label
        ><span
          ><input
            type="checkbox"
            v-model="queueOptions.auto_pause_blocked"
            @change="saveQueueOptions"
          />
          Suspend blocked accounts</span
        ></label
      >
    </details>
    <details ref="legacyDetails">
      <summary>Scheduling patterns</summary>
      <button v-for="saved in plans" :key="saved.id" @click="editPlan(saved)">
        {{ saved.name }}
      </button>
      <button @click="editPlan()">New template</button>
      <label>Pattern name<input v-model="plan.name" /></label>
      <label>Description<textarea v-model="plan.description" /></label>
      <label
        ><span
          ><input type="checkbox" v-model="plan.enabled" /> Schedule included</span
        ></label
      >
      <fieldset>
        <legend>Days of the week</legend>
        <label v-for="(d, i) in week" :key="d"
          ><span
            ><input type="checkbox" :value="i + 1" v-model="plan.days" />{{
              d
            }}</span
          ></label
        >
      </fieldset>
      <fieldset>
        <legend>Template devices</legend>
        <label v-for="p in online" :key="p.serial"
          ><span
            ><input
              type="checkbox"
              :value="p.serial"
              v-model="plan.devices"
            />{{ p.model }} · {{ p.serial }}</span
          ></label
        >
      </fieldset>
      <div v-for="(slot, i) in plan.slots" :key="i">
        <label>Slot time<input type="time" v-model="slot.time" /></label>
        <button @click="slotIndex = i">Slot parameters {{ i + 1 }}</button>
        <button @click="removeSlot(i)">Remove the slot</button>
      </div>
      <button @click="addSlot">Add a slot</button>
      <button @click="savePlan">Save the template</button>
    </details>
    <form @submit.prevent="review">
      <label
        >Device<select v-model="serial" required>
          <option value="">Select your phone</option>
          <option v-for="p in online" :key="p.serial" :value="p.serial">
            {{ p.model }} · {{ p.serial }}
          </option>
        </select></label
      >
      <fieldset v-if="online.length > 1">
        <legend>Additional devices</legend>
        <label
          v-for="p in online.filter((p) => p.serial !== serial)"
          :key="p.serial"
          ><span
            ><input
              type="checkbox"
              :value="p.serial"
              v-model="extraDevices"
            />{{ p.model }} · {{ p.serial }}</span
          ></label
        >
      </fieldset>
      <label v-if="slotIndex === null"
        >Launch parameters<select
          v-model="configSource"
          @change="editingGroup = false"
        >
          <option value="custom">Your settings</option>
          <option value="group">Group settings</option>
        </select></label
      >
      <template v-if="configSource === 'group'">
        <label
          >Group of devices<select v-model="groupId" :disabled="editingGroup">
            <option :value="0">Default</option>
            <option v-for="group in groups" :key="group.id" :value="group.id">
              {{ group.name }}
            </option>
          </select></label
        >
        <button
          v-if="!editingGroup && slotIndex === null"
          type="button"
          :disabled="!groupReady"
          @click="editingGroup = true"
        >
          Change the settings of the group
        </button>
      </template>
      <template
        v-if="slotIndex !== null || configSource === 'custom' || editingGroup"
      >
        <label
          >Source<select v-model="fields.browse">
            <option value="for_you">{{ fields.platform === 'threads' ? 'For You' : 'Reels' }}</option>
            <option value="following">Following</option>
            <option value="search">Search</option>
          </select></label
        >
        <label v-if="fields.browse === 'search'"
          >Search topics<textarea v-model="fields.topic" :maxlength="fields.platform === 'threads' ? undefined : 1000" />
        </label>
        <label v-if="!editingGroup && slotIndex === null"
          ><span
            ><input v-model="fields.scheduled" type="checkbox" /> Set a launch time</span
          ></label
        >
        <template
          v-if="!editingGroup && slotIndex === null && fields.scheduled"
        >
          <label
            >Date on Mac<input
              type="date"
              :value="effectiveDate()"
              @input="scheduledDate = $event.target.value"
          /></label>
          <label
            >Time on the Mac<input
              type="time"
              required
              v-model="fields.scheduledTime"
          /></label>
        </template>
        <fieldset>
          <legend>Duration</legend>
          <label
            >One video, from (sec.)<input
              type="number"
              required
              v-model.number="fields.view_min"
              min="10"
              :max="fields.view_max"
          /></label>
          <label
            >Before<input
              type="number"
              required
              v-model.number="fields.view_max"
              :min="fields.view_min"
              max="180"
          /></label>
          <label
            >Warm-up, from (min)<input
              type="number"
              required
              :step="fields.platform === 'threads' ? 1 : 'any'"
              v-model.number="fields.minutes_min"
              min="5"
              :max="fields.minutes_max"
          /></label>
          <label
            >Do (min)<input
              type="number"
              required
              :step="fields.platform === 'threads' ? 1 : 'any'"
              v-model.number="fields.minutes_max"
              :min="fields.minutes_min"
              max="60"
          /></label>
        </fieldset>
        <fieldset>
          <legend>Probability of action {{ fields.platform === 'threads' ? 'publication' : 'roller-side' }}</legend>
          <label v-if="fields.platform === 'threads'">Repost, %<input required type="number" v-model.number="fields.repost_probable" min="0" max="100" /></label>
          <label
            >I like it, %<input
              required
              type="number"
              v-model.number="fields.like"
              min="0"
              max="100"
          /></label>
          <label
            >Follow, %<input
              required
              type="number"
              v-model.number="fields.follow"
              min="0"
              max="100"
          /></label>
          <label
            >Conservation, %<input
              required
              type="number"
              v-model.number="fields.save"
              min="0"
              max="100"
          /></label>
          <label
            >Commentary, %<input
              required
              type="number"
              v-model.number="fields.comment"
              min="0"
              max="100"
          /></label>
        </fieldset>
        <fieldset v-if="fields.comment > 0">
          <legend>Comments</legend>
          <label
            ><span
              ><input type="checkbox" v-model="fields.generate_by_chatgpt" />
              Generate comments through ChatGPT</span
            ></label
          >
          <template v-if="fields.generate_by_chatgpt">
            <label
              >URL API<input type="url" v-model="fields.chatgpt_settings.url"
            /></label>
            <label
              >API key<input
                type="password"
                autocomplete="off"
                v-model="fields.chatgpt_settings.api_key"
            /></label>
            <label
              >Model<input v-model="fields.chatgpt_settings.model"
            /></label>
            <label
              >System instruction<textarea
                v-model="fields.chatgpt_settings.system_prompt"
              />
            </label>
            <button
              type="button"
              @click="testCompletion"
              :disabled="testingCompletion"
            >
              Check the generation
            </button>
            <output>{{
              testingCompletion ? 'Checking in…' : completionResult
            }}</output>
          </template>
          <template v-else>
            <label
              >Texts, one per line<textarea
                rows="4"
                v-model="fields.messages"
              />
            </label>
            <CommentCompose v-if="fields.platform === 'threads'" v-model="fields.messages" />
            <label
              ><span
                ><input type="checkbox" v-model="fields.emoji" /> Add an emoji</span
              ></label
            ><label
              >All right<select v-model="fields.sequential">
                <option :value="false">Random</option>
                <option :value="true">Consistent</option>
              </select></label
            >
            <label
              >Where to send<select v-model="fields.reply">
                <option :value="false">Towards publication</option>
                <option :value="true">Response to the first comment</option>
              </select></label
            >
          </template>
        </fieldset>
        <fieldset v-if="editingGroup">
          <legend>Autowarming of the group</legend>
          <label
            ><span
              ><input type="checkbox" v-model="groupAuto" /> Autowarming on</span
            ></label
          >
          <label
            >Comma launch time<input
              v-model="groupTimes"
              placeholder="09:00,18:30"
          /></label>
          <label v-for="p in online" :key="p.serial"
            ><span
              ><input
                type="checkbox"
                v-model="assignedDevices"
                :value="p.serial"
              />{{ p.model }} · {{ p.serial }}</span
            ></label
          >
          <template
            v-for="device in assignedDevices"
            :key="'primary-' + device"
          >
            <button
              v-if="groupId > 0 && assignedGroup(device) !== groupId"
              type="button"
              @click="makePrimary(device)"
            >
              Assign primary to {{ device }}
            </button>
          </template>
        </fieldset>
        <button v-if="editingGroup" type="button" @click="saveGroup">
          Save group settings
        </button>
      </template>
      <details>
        <summary>Extended parameters</summary>
        <template v-if="slotIndex !== null">
          <label
            >First delay, from (min)<input
              type="number"
              min="0"
              :max="fields.initial_delay_max"
              v-model.number="fields.initial_delay_min"
          /></label>
          <label
            >First delay, before (min)<input
              type="number"
              :min="fields.initial_delay_min"
              v-model.number="fields.initial_delay_max"
          /></label>
        </template>
        <label
          >Minimum interval between tasks, min.<input
            type="number"
            min="0"
            :max="launcher.task_interval[1]"
            v-model.number="launcher.task_interval[0]"
        /></label>
        <label
          >Maximum interval, min.<input
            type="number"
            :min="launcher.task_interval[0]"
            max="1440"
            v-model.number="launcher.task_interval[1]"
        /></label>
        <label><input type="checkbox" v-model="launcher.rotate_proxy" /> Changing IP before the task</label>
        <label v-if="slotIndex === null || fields.platform !== 'threads'"
          >Pre-task script<select
            v-model="launcher.before_task_script_id"
          >
            <option :value="null">No script</option>
            <option
              v-for="script in scripts.filter(
                (s) =>
                  s.enabled && ['generic', fields.platform].includes(s.platform),
              )"
              :key="script.id"
              :value="script.id"
            >
              {{ script.name }}
            </option>
          </select></label
        >
        <template v-if="launcher.before_task_script_id && (slotIndex === null || fields.platform !== 'threads')">
          <label
            >Waiting after the script, sec.<input
              type="number"
              min="0"
              max="600"
              v-model.number="launcher.before_task_wait_secs"
          /></label>
          <label
            ><span
              ><input
                type="checkbox"
                v-model="launcher.before_task_continue_on_error"
              />
              Continue if script error occurs</span
            ></label
          >
        </template>
        <label
          >Official packages {{ platformNames[fields.platform] }} comma<input
            :value="launcher.officialPackagesByPlatform[fields.platform].join(', ')"
            @change="
              launcher.officialPackagesByPlatform[fields.platform] =
                $event.target.value
                  .split(',')
                  .map((v) => v.trim())
                  .filter(Boolean)
            "
        /></label>
        <label
          >Clone prefix<input
            v-model="launcher.clonePackagePrefixByPlatform[fields.platform]"
        /></label>
        <label
          ><span
            ><input type="checkbox" v-model="launcher.enable_multi_account" />
            Multiple accounts</span
          ></label
        >
        <label v-if="launcher.enable_multi_account"
          >Switching method<select v-model="launcher.switch_account_method">
            <option value="profile">Profile</option>
            <option value="settings">Instagram settings</option>
          </select></label
        >
        <label
          >Waiting for dialogue, sec.<input
            type="number"
            min="0"
            max="300"
            v-model.number="fields.dialog_wait_time"
        /></label>
        <label
          >Language {{ platformNames[fields.platform] }}<select v-model="fields.language">
            <option value="">Identify by screen</option>
            <option value="ru">Russian</option>
            <option value="en">English</option>
            <option value="zh">中文</option>
            <option value="id">Bahasa Indonesia</option>
            <option value="uk">Ukrainian</option>
          </select></label
        >
        <label
          ><span
            ><input
              :checked="closeApp"
              :disabled="preferenceBusy"
              @change="setCloseApp"
              type="checkbox"
            />
            Close the application after the task</span
          ></label
        >
      </details>
      <button v-if="slotIndex !== null" type="button" @click="slotIndex = null">
        Ready · Slot parameters
      </button>
      <button
        v-else
        :disabled="
          editingGroup ||
          !groupReady ||
          !phone ||
          !profileReady ||
          issuing ||
          preferenceBusy
        "
      >
        Prepare launch
      </button>
    </form>
    <div v-if="confirmation" role="dialog" aria-label="Confirm warm-up">
      <h2>Start the warm-up on {{ confirmation.model }}?</h2>
      <ul>
        <li
          v-for="target in confirmation.targets"
          :key="JSON.stringify(target)"
        >
          {{ target.serial }} · {{ target.package }} ·
          {{ target.username || 'Current account' }}
          <time v-if="target.due"
            >· {{ new Date(target.due * 1000).toLocaleString('en-US') }}</time
          >
        </li>
      </ul>
      <p v-for="(profile, id) in confirmation.profiles" :key="id">
        {{ id }} · {{ profile.minutes_min }}–{{ profile.minutes_max }} min.
        Matrih+ will browse {{ profile.platform === 'threads' ? 'Threads posts' : 'Instagram Reels' }} and install its Android agent if needed.
        Action probabilities: likes {{ profile.like }}%, follows {{ profile.follow }}%, saves {{ profile.save }}%, comments {{ profile.comment }}%<template v-if="profile.platform === 'threads'">, reposts {{ profile.repost_probable }}%</template>.
        {{ platformNames[profile.platform] }}
        {{ profile.close_app ? 'will close when the task ends.' : 'will stay open when the task ends.' }}
        <span v-if="profile.start_at"
          >Start {{ new Date(profile.start_at * 1000).toLocaleString('en-US') }}.</span
        >
      </p>
      <p v-if="confirmation.blockingErrors.length">
        {{ confirmation.blockingErrors.join(', ') }}
      </p>
      <button :disabled="confirmation.blockingErrors.length > 0" @click="start">
        Allow launch on the phone
      </button>
      <button @click="confirmation = null">Cancel</button>
    </div>
    <div v-if="tasks.length">
      <h2>Warm-up queue</h2>
      <button type="button" @click="emit('tasks')">All tasks</button>
      <button v-if="tasks.some(t => t.state === 'failed')" @click="retryTask(null)">Repeat all failed tasks</button>
      <ol>
        <li v-for="task in tasks" :key="task.id">
          {{ task.serial }} · {{ stateLabel[task.state] }} {{ task.message }}
          <button
            v-if="['failed', 'cancelled'].includes(task.state)"
            :disabled="task.retry_count >= (queueOptions.max_retry_count || 3)"
            @click="retryTask(task.id)"
          >
            Retry
          </button>
          <button @click="showLog(task.id)">Log</button>
          <ol v-if="logTask === task.id" aria-label="Journal of the task">
            <li v-for="line in taskLines" :key="line.id">{{ new Date(line.created * 1000).toLocaleTimeString('en-US') }} · {{ line.message }}</li>
          </ol>
          <button @click="duplicateTask(task)">Duplicate</button>
          <button
            v-if="['pending', 'running'].includes(task.state)"
            @click="cancelTask(task.id)"
          >
            Cancel the task
          </button>
        </li>
      </ol>
    </div>
    <button
      v-for="(_, id) in tasks.length ? {} : active"
      :key="id"
      @click="stop(id)"
    >
      Stop · {{ id }}
    </button>
    <p v-if="error" role="alert" style="white-space: pre-line">{{ error }}</p>
    <ol v-if="messages.length" aria-label="Warm-up log">
      <li v-for="(entry, i) in messages" :key="i">
        {{ entry.time }} · {{ entry.serial }} · {{ entry.message }}
      </li>
    </ol>
  </section>
</template>
<style scoped>
.warmup {
  padding: 20px 28px;
  max-width: 850px;
}
.warmup form {
  display: grid;
  gap: 16px;
}
.warmup label {
  display: grid;
  gap: 5px;
}
.warmup fieldset {
  display: flex;
  gap: 16px;
  flex-wrap: wrap;
  border: 1px solid #bac8c4;
  border-radius: 8px;
}
.warmup input,
.warmup select {
  padding: 6px;
}
.warmup input {
  width: 85px;
}
.warmup button {
  justify-self: start;
}
.warmup [role='dialog'] {
  margin: 18px 0;
  padding: 14px;
  background: white;
  border: 1px solid #bac8c4;
}
.warmup ol {
  max-height: 220px;
  overflow: auto;
}
</style>
