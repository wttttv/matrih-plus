<script setup>
import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { copyParameters, hookWait, taskDeviceLabel } from './taskPresentation'
import TaskLaunchWarnings from './TaskLaunchWarnings.vue'

const props = defineProps({ phones: Array, platforms: Array })
const emit = defineEmits(['notice', 'tasks', 'devices'])
const dialog = ref(null)
const warnings = ref(null)
const form = ref(null)
const serials = ref([])
const accounts = ref([])
const scripts = ref([])
const datasets = ref([])
const dataset = ref(null)
const page = ref(1)
const preview = ref(null)
const assignmentIndex = ref(0)
const assignmentPage = ref(1)
const busy = ref(false)
const error = ref('')
const importResult = ref(null)
const importPage = ref(1)
const importIssues = { empty: 'Empty line', invalid_profile: 'Incorrect profile name',
  invalid_link: 'Incorrect or unsupported reference to publication', duplicate: 'The target is already in the kit' }
const labels = { instagram: 'Instagram', threads: 'Threads' }
const actions = { follow: 'Follow', unfollow: 'Unfollow', message: 'Personal message', view: 'Viewing', like: 'Like', favorite: 'Conservation', repost: 'Repose', comment: 'Commentary' }
const defaultPackage = { instagram: 'com.instagram.android', threads: 'com.instagram.barcelona' }
const pageSize = 20
let generation = 0
let revision = 0

const available = computed(() => props.phones.filter(phone => phone.state === 'device' || !phone.state))
const physical = phone => phone.real_serial || phone.serial
const executors = computed(() => accounts.value.filter(account => available.value.some(phone =>
  serials.value.includes(phone.serial) && physical(phone) === account.serial)))
const group = computed(() => preview.value?.plan.assignments[assignmentIndex.value])
const assignedEntries = computed(() => {
  if (!group.value) return []
  const start = group.value.start + (assignmentPage.value - 1) * pageSize
  return preview.value.plan.entries.slice(start, Math.min(start + pageSize, group.value.end))
})

watch([form, serials], () => { revision++; preview.value = null }, { deep: true, flush: 'sync' })

function defaults(platform, prefs = {}) {
  return {
    platform, dataType: 'usernames', datasetId: '', account: '', strategy: 'shared_pool',
    label: '', rawText: '', importMode: 'append', merge: false, previousTarget: null, datasetChoices: {},
    incompleteCopy: false, copyConfirmed: false,
    packages: (prefs.officialPackagesByPlatform?.[platform] ?? [defaultPackage[platform]]).join(', '),
    prefix: prefs.clonePackagePrefixByPlatform?.[platform] ?? '',
    method: prefs.switch_account_method ?? 'profile', rotate: prefs.rotate_proxy ?? false,
    close: prefs.close_app ?? true, startWait: prefs.dialog_wait_time ?? 0,
    min: 0, max: 0, hook: prefs.before_task_script_id ?? '', wait: prefs.before_task_wait_secs ?? 0,
    continueOnError: prefs.before_task_continue_on_error ?? false,
    settings: {
      access_method: 'search', task_finish_wait_time: 30,
      features: { follow_users: false, unfollow_users: false, send_dm: false, boost_posts: false, mass_comment: false },
      post_settings: { skip_posts_count: 0, max_posts_count: 1, repeat_times: 1, view_durations: [5, 30],
        enable_like: false, enable_favorite: false, enable_repost: false },
      dm_settings: { message_contents: '', message_order: 'random', message_format: 'multiline',
        insert_emoji: false, generate_by_chatgpt: false, chatgpt_prompt: '' },
      comment_settings: { comment_content: '', comment_order: 'random', insert_emoji: false, generate_by_chatgpt: false },
    },
  }
}

function overlaySettings(target, source) {
  if (!source || typeof source !== 'object' || Array.isArray(source)) return false
  let complete = true
  for (const [key, value] of Object.entries(target)) {
    const saved = source[key]
    if (value && typeof value === 'object' && !Array.isArray(value)) {
      complete = overlaySettings(value, saved) && complete
      continue
    }
    const choices = { access_method: ['search', 'direct'], message_order: ['random', 'sequential'],
      comment_order: ['random', 'sequential'], message_format: ['multiline', 'spintax'] }[key]
    const valid = Array.isArray(value) ? Array.isArray(saved) && saved.length === value.length && saved.every(Number.isSafeInteger)
      : choices ? choices.includes(saved) : typeof value === 'number' ? Number.isSafeInteger(saved) : typeof value === typeof saved
    if (valid) target[key] = saved
    else complete = false
  }
  return complete
}

function restoreCopyOptions(current, saved) {
  const options = { method: 'switch_account_method', rotate: 'rotate_proxy', close: 'close_app',
    min: 'min_interval', max: 'max_interval', wait: 'before_task_wait_secs',
    continueOnError: 'before_task_continue_on_error', startWait: 'dialog_wait_time' }
  let complete = true
  for (const [field, key] of Object.entries(options)) {
    const value = saved?.[key]
    const valid = field === 'method' ? ['profile', 'settings'].includes(value)
      : typeof current[field] === 'number' ? Number.isSafeInteger(value) && value >= 0 : typeof value === typeof current[field]
    if (valid) current[field] = value
    else complete = false
  }
  const hook = saved?.before_task_custom_script_id
  if (hook === null || Number.isSafeInteger(hook) && hook > 0) current.hook = hook ?? ''
  else complete = false
  return complete
}

async function operation(work) {
  if (busy.value) return
  const ticket = generation
  busy.value = true
  error.value = ''
  try { await work(ticket) }
  catch (failure) { if (ticket === generation) error.value = String(failure) }
  finally { if (ticket === generation) busy.value = false }
}

async function open(selection = [], row = null) {
  generation++
  busy.value = false
  dataset.value = null
  datasets.value = []
  importResult.value = null
  accounts.value = []
  form.value = null
  if (!dialog.value.open) dialog.value.showModal()
  await operation(async ticket => {
    const [prefs, custom, persisted, saved] = await Promise.all([invoke('load_launch_options'), invoke('list_warmup_scripts'),
      row ? null : invoke('load_super_marketing_settings'), row ? copyParameters(invoke, row) : null])
    if (ticket !== generation) return
    const job = ({ ...row?.config, ...saved }).campaign
    const platform = job?.options?.platform ?? row?.platform ?? props.platforms[0]
    if (!props.platforms.includes(platform)) throw Error('Platform unavailable')
    const current = defaults(platform, prefs)
    if (Number.isSafeInteger(job?.target?.account_id) && job.target.account_id > 0 &&
      Number.isSafeInteger(job.target.android_user) && job.target.android_user >= 0 &&
      [job.target.serial, job.target.username, job.target.package].every(value => typeof value === 'string' && value.trim()) &&
      Array.isArray(job.entries) && job.entries.length && job.entries.every(entry => typeof entry?.value === 'string' && entry.value.trim()) &&
      ['usernames', 'post_links'].includes(job.data_type)) {
      current.account = job.target.account_id
      current.previousTarget = job.target
      current.dataType = job.data_type
      current.rawText = job.entries.map(entry => entry.value).join('\n')
      current.label = 'A copy of the campaign ' + row.id
      const strategyComplete = ['shared_pool', 'consume_once'].includes(job.strategy)
      if (strategyComplete) current.strategy = job.strategy
      current.merge = !!job.tolerant_failures
      current.packages = job.target.package
      current.prefix = ''
      const settingsComplete = overlaySettings(current.settings, job.settings)
      const optionsComplete = restoreCopyOptions(current, job.options)
      current.incompleteCopy = !settingsComplete || !optionsComplete || !strategyComplete || typeof job.tolerant_failures !== 'boolean' ||
        !!(job.settings?.features?.report_account || job.settings?.features?.reportAccount || job.settings?.post_settings?.enable_share)
    } else if (row) {
      current.incompleteCopy = true
    } else if (persisted) {
      if (['usernames', 'post_links'].includes(persisted.data_type)) current.dataType = persisted.data_type
      current.datasetChoices = {usernames: persisted.usernames_dataset, post_links: persisted.post_links_dataset}
      current.merge = !!persisted.merge_same_username_tasks
      if (persisted.task_interval?.length === 2) [current.min, current.max] = persisted.task_interval
      overlaySettings(current.settings, persisted.settings)
      if (platform === 'instagram') current.settings.post_settings.enable_repost = false
      if (current.dataType === 'post_links') Object.assign(current.settings.features, {follow_users: false, unfollow_users: false, send_dm: false})
    }
    form.value = current
    scripts.value = custom ?? []
    serials.value = available.value.filter(phone => selection.includes(phone.serial) || selection.includes(physical(phone)))
      .map(phone => phone.serial)
    await Promise.all([loadDatasets(ticket), loadAccounts(ticket)])
    if (ticket === generation) await restoreDataset(ticket)
  })
}

async function loadAccounts(ticket) {
  const platform = form.value.platform
  const rows = await invoke('list_switch_accounts', { platform })
  if (ticket === generation && platform === form.value.platform) accounts.value = rows ?? []
}

async function loadDatasets(ticket) {
  const type = form.value.dataType
  const rows = await invoke('list_super_marketing_datasets', { dataType: type })
  if (ticket === generation && form.value.dataType === type) datasets.value = rows ?? []
}

async function loadDataset(ticket, selectedPage = 1, adopt = false) {
  const id = form.value.datasetId
  if (!id) { dataset.value = null; return }
  const view = await invoke('get_super_marketing_dataset', { id, pageNo: selectedPage, limit: pageSize })
  if (ticket !== generation || form.value.datasetId !== id) return
  dataset.value = view
  page.value = selectedPage
  if (adopt) {
    form.value.label = view.dataset.label
    form.value.strategy = view.dataset.strategy
    form.value.datasetChoices[form.value.dataType] = id
  }
}

async function restoreDataset(ticket) {
  const saved = form.value.datasetChoices[form.value.dataType]
  if (datasets.value.some(item => item.id === saved)) {
    form.value.datasetId = saved
    await loadDataset(ticket, 1, true)
  }
}

function chooseType() {
  form.value.datasetId = ''
  form.value.label = ''
  form.value.strategy = 'shared_pool'
  dataset.value = null
  importResult.value = null
  if (form.value.dataType === 'post_links') Object.assign(form.value.settings.features, { follow_users: false, unfollow_users: false, send_dm: false })
  operation(async ticket => { await loadDatasets(ticket); await restoreDataset(ticket) })
}

function choosePlatform() {
  const current = form.value
  current.account = ''
  current.previousTarget = null
  current.packages = defaultPackage[current.platform]
  current.prefix = ''
  if (current.platform === 'instagram') current.settings.post_settings.enable_repost = false
  operation(loadAccounts)
}

function chooseExecutor() {
  if (form.value.account !== form.value.previousTarget?.account_id) form.value.previousTarget = null
}

function chooseDataset() {
  importResult.value = null
  dataset.value = null
  form.value.label = ''
  form.value.strategy = 'shared_pool'
  operation(ticket => loadDataset(ticket, 1, true))
}

function readFile(event) {
  const file = event.target.files?.[0]
  if (!file) return
  operation(async ticket => {
    const content = await file.text()
    if (ticket === generation) form.value.rawText = content
  })
  event.target.value = ''
}

function importEntries() {
  if (form.value.datasetId && form.value.importMode === 'replace' && !window.confirm('Replace all goals in the selected set?')) return
  operation(async ticket => {
    const current = form.value
    const result = await invoke('import_super_marketing_dataset', { request: {
      dataset_id: current.datasetId || null, data_type: current.dataType, strategy: current.strategy,
      label: current.label, raw_text: current.rawText, mode: current.importMode,
    } })
    if (ticket !== generation) return
    importResult.value = result.summary
    importPage.value = 1
    if (!result.dataset) { error.value = 'There are no correct import targets'; return }
    current.datasetId = result.dataset.id
    if (!result.summary.rejections?.length && !result.summary.truncated) current.rawText = ''
    await Promise.all([loadDatasets(ticket), loadDataset(ticket, 1, true)])
  })
}

function editDataset(action, entryId) {
  const current = form.value
  if (!current.datasetId) return
  if (action === 'clear' && !window.confirm('Remove all the targets in the selected set?')) return
  if (action === 'delete' && !window.confirm('Delete the selected set?')) return
  if (action === 'release_entry' && !window.confirm('Make the goal available for a new campaign?')) return
  operation(async ticket => {
    const changes = action === 'edit' ? { label: current.label, strategy: current.strategy } : entryId ? { entry_id: entryId } : {}
    await invoke('change_super_marketing_dataset', { id: current.datasetId, changeRequest: { action, ...changes } })
    if (ticket !== generation) return
    revision++
    preview.value = null
    if (action === 'delete') { delete current.datasetChoices[current.dataType]; current.datasetId = ''; current.label = ''; dataset.value = null }
    await Promise.all([loadDatasets(ticket), loadDataset(ticket, 1, true)])
  })
}

function request() {
  const current = form.value
  return {
    serials: serials.value.slice(), dataset_id: current.datasetId,
    merge_same_username_tasks: current.merge, settings: JSON.parse(JSON.stringify(current.settings)), previous_target: current.previousTarget,
    options: { platform: current.platform, account_id: current.account || null,
      official_packages: current.packages.split(',').map(value => value.trim()).filter(Boolean), clone_package_prefix: current.prefix,
      switch_account_method: current.method, rotate_proxy: current.rotate, close_app: current.close,
      min_interval: current.min, max_interval: current.max, dialog_wait_time: current.startWait,
      before_task_custom_script_id: Number(current.hook) || null, before_task_wait_secs: hookWait(current.wait),
      before_task_continue_on_error: current.continueOnError },
  }
}

function create() {
  const confirmed = preview.value
  if (!confirmed?.token || !confirmed.plan.task_count) return
  const version = revision
  const launch = request()
  operation(async ticket => {
    const allowed = await warnings.value.check({ serials: launch.serials, platform: launch.options.platform,
      multi: !launch.options.account_id, packages: launch.options.official_packages, prefix: launch.options.clone_package_prefix,
      min_interval: launch.options.min_interval, max_interval: launch.options.max_interval }, launch.options)
    if (!allowed || ticket !== generation || version !== revision) return
    let result
    try { result = await invoke('create_super_marketing', { launch, token: confirmed.token }) }
    catch (failure) { if (ticket === generation) preview.value = null; throw failure }
    if (ticket !== generation) return
    preview.value = null
    emit('notice', 'Lined up: ' + result.ids.length)
    error.value = result.errors?.join(' · ') ?? ''
    if (result.ids.length) {
      const current = form.value
      try { await invoke('save_super_marketing_settings', { settings: {data_type: current.dataType,
        usernames_dataset: current.datasetChoices.usernames ?? null, post_links_dataset: current.datasetChoices.post_links ?? null,
        merge_same_username_tasks: current.merge, task_interval: [current.min,current.max], settings: launch.settings} }) }
      catch { emit('notice', 'Campaign put in line, form settings not preserved') }
      dialog.value.close()
      emit('tasks')
    }
  })
}

function previewLaunch() {
  if (form.value.incompleteCopy && !form.value.copyConfirmed) return
  const version = revision
  const launch = request()
  operation(async ticket => {
    const result = await invoke('preview_super_marketing', { launch })
    if (ticket !== generation || version !== revision) return
    assignmentIndex.value = 0
    assignmentPage.value = 1
    preview.value = result
  })
}

function close() {
  if (busy.value) return
  generation++
  dialog.value.close()
}
defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" class="campaign" aria-labelledby="campaign-title" @cancel.prevent="close">
    <h2 id="campaign-title">Campaigns</h2>
    <p v-if="error" role="alert">{{ error }}</p>
    <template v-if="form">
      <fieldset :disabled="busy">
        <legend>Assignment</legend>
        <label>Platform <select v-model="form.platform" @change="choosePlatform"><option v-for="name in platforms" :key="name" :value="name">{{ labels[name] }}</option></select></label>
        <div class="choices">
          <label v-for="phone in available" :key="phone.serial"><input type="checkbox" v-model="serials" :value="phone.serial"> {{ phone.model }} · {{ taskDeviceLabel(phones, phone.serial) }}</label>
        </div>
        <label>Implementers <select v-model="form.account" @change="chooseExecutor"><option value="">All appropriate accounts</option><option v-for="account in executors" :key="account.id" :value="account.id">@{{ account.username }} · {{ account.package }}</option></select></label>
        <button v-if="form.previousTarget" type="button" @click="form.previousTarget = null">Update assignment</button>
        <label>Packages <input v-model="form.packages"></label><label>Clone prefix <input v-model="form.prefix"></label>
        <label class="wide"><input v-model="form.merge" type="checkbox"> Consolidate the goals of one performer into a task</label>
      </fieldset>
      <fieldset :disabled="busy">
        <legend>Set of objectives</legend>
        <label>Source <select v-model="form.dataType" @change="chooseType"><option value="usernames">Profiles</option><option value="post_links">References to publications</option></select></label>
        <label>Set <select v-model="form.datasetId" @change="chooseDataset"><option value="">New set</option><option v-for="item in datasets" :key="item.id" :value="item.id">{{ item.label || 'Set '+item.id }} · {{ item.total }}</option></select></label>
        <label>Title: <input v-model="form.label" maxlength="200"></label>
        <label>Distribution <select v-model="form.strategy"><option value="shared_pool">General list</option><option value="consume_once">Single assignment</option></select></label>
        <button v-if="form.datasetId" type="button" @click="editDataset('edit')">Save the settings of the set</button>
        <label>Import <select v-model="form.importMode"><option value="append">Add</option><option value="replace">Replace</option></select></label>
        <label class="wide">Goals, one per line <textarea v-model="form.rawText" rows="4"></textarea></label>
        <input type="file" accept=".txt,.csv" aria-label="Imports from TXT or CSV" @change="readFile">
        <button type="button" :disabled="!form.rawText.trim()" @click="importEntries">Import</button>
        <p v-if="importResult" class="wide" role="status">Added {{ importResult.inserted }} • Repeats {{ importResult.duplicates }} • Inadmissible {{ importResult.invalid }} • Empty {{ importResult.skipped_empty }}<template v-if="importResult.truncated"> • Beyond imports {{ importResult.truncated }}</template></p>
        <div v-if="importResult?.rejections?.length" class="wide">
          <ul aria-label="Rejected lines of import">
            <li v-for="entry in importResult.rejections.slice((importPage - 1) * pageSize, importPage * pageSize)" :key="entry.line">
              Line {{ entry.line }} · {{ importIssues[entry.reason] }}<template v-if="entry.value"> · {{ entry.value }}</template>
            </li>
          </ul>
          <button v-if="importPage > 1" type="button" @click="importPage--">Previous causes</button>
          <button v-if="importPage * pageSize < importResult.rejections.length" type="button" @click="importPage++">The following reasons:</button>
        </div>
        <template v-if="dataset">
          <p class="wide">Total {{ dataset.dataset.total }} • Available {{ dataset.dataset.available }} • Appointed {{ dataset.dataset.consumed }}</p>
          <ul class="wide"><li v-for="entry in dataset.entries" :key="entry.id">{{ entry.value }} <button type="button" @click="editDataset('remove_entry',entry.id)">Put it away</button><button v-if="entry.consumed" type="button" @click="editDataset('release_entry',entry.id)">Back in set</button></li></ul>
          <button type="button" :disabled="page <= 1" @click="operation(ticket => loadDataset(ticket, page - 1))">Back</button>
          <button type="button" :disabled="page * pageSize >= dataset.dataset.total" @click="operation(ticket => loadDataset(ticket, page + 1))">Next</button>
          <button type="button" @click="editDataset('clear')">Clear the kit</button>
          <button type="button" @click="editDataset('delete')">Delete the kit</button>
        </template>
      </fieldset>
      <fieldset :disabled="busy">
        <legend>Actions</legend>
        <template v-if="form.dataType === 'usernames'">
          <label>Opening a profile <select v-model="form.settings.access_method"><option value="search">Search</option><option value="direct">Direct reference</option></select></label>
          <label><input v-model="form.settings.features.follow_users" type="checkbox"> Follow</label>
          <label><input v-model="form.settings.features.unfollow_users" type="checkbox"> Unfollow</label>
          <label><input v-model="form.settings.features.send_dm" type="checkbox"> Personal message</label>
        </template>
        <label><input v-model="form.settings.features.boost_posts" type="checkbox"> Action with publications</label>
        <label><input v-model="form.settings.features.mass_comment" type="checkbox"> Commentary</label>
        <template v-if="form.settings.features.boost_posts || form.settings.features.mass_comment">
          <template v-if="form.dataType === 'usernames'"><label>Skip the first ones <input v-model.number="form.settings.post_settings.skip_posts_count" type="number" min="0" max="8"></label><label>Maximum posts <input v-model.number="form.settings.post_settings.max_posts_count" type="number" min="1" max="50"></label></template>
        </template>
        <template v-if="form.settings.features.boost_posts">
          <label>Repeats <input v-model.number="form.settings.post_settings.repeat_times" type="number" min="1" max="20"></label>
          <label>View from, with <input v-model.number="form.settings.post_settings.view_durations[0]" type="number" min="0" max="300"></label>
          <label>View before, with <input v-model.number="form.settings.post_settings.view_durations[1]" type="number" min="0" max="300"></label>
          <label><input v-model="form.settings.post_settings.enable_like" type="checkbox"> Like</label><label><input v-model="form.settings.post_settings.enable_favorite" type="checkbox"> Conservation</label>
          <label v-if="form.platform === 'threads'"><input v-model="form.settings.post_settings.enable_repost" type="checkbox"> Repose</label>
        </template>
        <template v-if="form.settings.features.send_dm">
          <label class="wide">Text of the communication <textarea v-model="form.settings.dm_settings.message_contents" rows="3"></textarea></label>
          <label>Format <select v-model="form.settings.dm_settings.message_format"><option value="multiline">By the lines</option><option value="spintax">Spintax</option></select></label>
          <label>Order of communications <select v-model="form.settings.dm_settings.message_order"><option value="random">Random</option><option value="sequential">Consistent</option></select></label>
          <label><input v-model="form.settings.dm_settings.insert_emoji" type="checkbox"> Emoji in the message</label>
          <label><input v-model="form.settings.dm_settings.generate_by_chatgpt" type="checkbox"> Generate a message</label>
          <label v-if="form.settings.dm_settings.generate_by_chatgpt" class="wide">Instruction for communication <textarea v-model="form.settings.dm_settings.chatgpt_prompt"></textarea></label>
        </template>
        <template v-if="form.settings.features.mass_comment">
          <label class="wide">Options for comment <textarea v-model="form.settings.comment_settings.comment_content" rows="3"></textarea></label>
          <label>Order of comment <select v-model="form.settings.comment_settings.comment_order"><option value="random">Random</option><option value="sequential">Consistent</option></select></label>
          <label><input v-model="form.settings.comment_settings.insert_emoji" type="checkbox"> Emoji in comment</label>
          <label><input v-model="form.settings.comment_settings.generate_by_chatgpt" type="checkbox"> Generate a comment</label>
        </template>
      </fieldset>
      <details>
        <summary>Launch parameters</summary>
        <fieldset :disabled="busy" aria-label="Launch parameters">
          <label>Switching <select v-model="form.method"><option value="profile">Profile</option><option value="settings">From the settings</option></select></label>
          <label><input v-model="form.rotate" type="checkbox"> Change the IP</label><label><input v-model="form.close" type="checkbox"> Close the application</label>
          <label>Interval from, min <input v-model.number="form.min" type="number" min="0" max="10"></label><label>Interval before, min <input v-model.number="form.max" type="number" min="0" max="10"></label>
          <label>Waiting after start, with <input v-model.number="form.startWait" type="number" min="0" max="300"></label><label>Waiting at the end, with <input v-model.number="form.settings.task_finish_wait_time" type="number" min="0" max="300"></label>
          <label>Prescription <select v-model="form.hook"><option value="">Without a pre-script</option><option v-for="script in scripts" :key="script.id" :value="script.id">{{ script.name }}</option></select></label>
          <template v-if="form.hook"><label>A pause after the pre-script, with <input v-model.number="form.wait" type="number" min="0" max="600"></label><label><input v-model="form.continueOnError" type="checkbox"> Continue after the error of the prescription</label></template>
        </fieldset>
      </details>
      <label v-if="form.incompleteCopy" class="copy-warning">
        <input v-model="form.copyConfirmed" type="checkbox" :disabled="busy">
        The old task's incomplete, so I checked the resets, the targets and the performer.
      </label>
      <section v-if="preview" aria-label="Campaign preview">
        <h3>Appointments {{ preview.plan.assignment_count }} · Objectives {{ preview.plan.task_count }}</h3>
        <p v-for="issue in preview.issues?.errors" :key="issue">{{ issue }}</p>
        <template v-if="group">
          <label>Executor and device <select v-model.number="assignmentIndex" @change="assignmentPage = 1"><option v-for="(row,index) in preview.plan.assignments" :key="index" :value="index">@{{ preview.plan.targets[row.executor_index].username }} · {{ preview.plan.targets[row.executor_index].serial }} · {{ preview.plan.targets[row.executor_index].package }} · Android {{ preview.plan.targets[row.executor_index].android_user }}</option></select></label>
          <p>{{ [...preview.plan.profile_actions, ...preview.plan.post_actions].map(action => actions[action]).join(' → ') }}</p>
          <ol :start="group.start + (assignmentPage - 1) * pageSize + 1"><li v-for="entry in assignedEntries" :key="entry.id">{{ entry.value }}</li></ol>
          <button type="button" :disabled="assignmentPage <= 1" @click="assignmentPage--">Back to targets</button>
          <button type="button" :disabled="assignmentPage * pageSize >= group.end - group.start" @click="assignmentPage++">Next on the targets</button>
        </template>
      </section>
    </template>
    <footer><button type="button" :disabled="busy" @click="close">Close</button><button type="button" :disabled="busy || !form?.datasetId || !serials.length || (form.incompleteCopy && !form.copyConfirmed)" @click="previewLaunch">Preview</button><button type="button" :disabled="busy || !preview?.token" @click="create">queue up</button></footer>
    <TaskLaunchWarnings ref="warnings" :phones="phones" :version="() => revision" @devices="emit('devices')" @notice="emit('notice', $event)" />
  </dialog>
</template>

<style scoped>
.campaign { width: min(720px, 94vw); max-height: 90vh; overflow: auto; }
.copy-warning { display: block; margin-block: .8rem; }
fieldset { display: grid; grid-template-columns: repeat(auto-fit, minmax(210px, 1fr)); gap: .65rem; margin-block: .8rem; }
fieldset label { display: flex; align-items: center; gap: .45rem; }
fieldset label:has(textarea) { display: grid; }
.wide, .choices { grid-column: 1 / -1; }
.choices { display: flex; flex-wrap: wrap; gap: .65rem; }
textarea { width: 100%; }
footer { display: flex; justify-content: flex-end; gap: .5rem; margin-top: 1rem; }
</style>
