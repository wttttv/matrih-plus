<script>
// Coordinate the pending profile save across closing and reopening the editor.
let manualWrites=Promise.resolve()
</script>
<script setup>
import TaskLaunchWarnings from "./TaskLaunchWarnings.vue"
import {hookWait, copyParameters, copySchedule, creationSummary} from './taskPresentation'
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { targetApp } from './warmupPlatforms.js'
const emit=defineEmits(['plan-loaded','devices','copied','tasks'])
import CommentCompose from './CommentCompose.vue'
import { invoke } from '@tauri-apps/api/core'

const legacyDetails=ref(null)
const props = defineProps({ initialPlan:Object, initialTask:Object, phones: { type: Array, required: true } })
const online = computed(() => props.phones.filter(phone => phone.state === 'device'))
const selected = ref([])
watch(online, list => {
  const remaining = selected.value.filter(id => list.some(phone => phone.serial === id))
  if (remaining.length !== selected.value.length) selected.value = remaining
  if (list.length === 1 && !selected.value.length) selected.value = [list[0].serial]
}, { immediate: true })
const launch = reactive({
  hook:null, wait:0, continueOnError:false, source: 'custom', tasks: 1, min: 0, max: 0, multi: false, method: 'profile',
  rotate: false, close: true, packages: 'com.instagram.android', prefix: '', scheduled: false, date: '', time: '09:00',
})
const preview = ref(null)
let revision = 0
const form = reactive({
  videos_folder:'',captions_folder:'',schedule_type:'interval',interval_minutes:30,specific_times:['09:00','12:00','18:00'],
  repeat_times:1,shuffle_videos:false,video_delay_min:5,video_delay_max:15,post_caption:'',insert_emoji:false,
  comment_on_own_post:false,comment_on_own_post_delay_min:1,comment_on_own_post_delay_max:5,own_post_comment:'',own_post_comment_emoji:false,
  generate_by_chatgpt:false,chatgpt_settings:{url:'https://api.openai.com/v1/chat/completions',api_key:'',model:'gpt-4o-mini',system_prompt:'Generate a casual, engaging TikTok caption for this video. Keep it under 150 characters, use relevant hashtags, and make it trendy.'},
  placement: 'reel',
  post_way: 'addButton',
  trial_reel: false,
  enable_schedule_reels: false,
  add_sound: '-1',
  sound_name: '',
  custom_sound_keyword: '',
  content_type: 0,
  image_count: 1,
  material_source: 'materialLibrary',
  materials_tags: '',
  material_path: '',
  mark_material_used: true,
  captions: '',
  caption_format: 'multiline',
  post_ratio: 'default',
  origin_sound_volume: 50,
  add_sound_volume: 50,
  story_link: '',
  story_link_text: '',
  schedule_reels_time: '',
  ai_label: false,
  save_draft: false,
  enable_setup_cover: false,
  sound_wait_time: 10,
  sound_wait_time_min: 10,
  sound_wait_time_max: 15,
  upload_wait_time: 30,
  upload_wait_time_min: 30,
  upload_wait_time_max: 60,
})
const defaults = { ...form }
const fields = Object.keys(form)
const compatibilityFields=new Set(['videos_folder','captions_folder','schedule_type','interval_minutes','specific_times','repeat_times','shuffle_videos','video_delay_min','video_delay_max','post_caption','insert_emoji','comment_on_own_post','comment_on_own_post_delay_min','comment_on_own_post_delay_max','own_post_comment','own_post_comment_emoji'])
const slotDefaults={...defaults,chatgpt_settings:{...defaults.chatgpt_settings,system_prompt:''}}
const slotFields=fields.filter(key=>!compatibilityFields.has(key))
const brand = targetApp()
const platform = ref(brand === 'threads' ? 'threads' : 'instagram')
const isThreads = computed(() => platform.value === 'threads')
let packageSettings = {}
function loadPackages() {
  const name = platform.value
  launch.packages = (packageSettings.officialPackagesByPlatform?.[name] || [isThreads.value ? 'com.instagram.barcelona' : 'com.instagram.android']).join(',')
  launch.prefix = packageSettings.clonePackagePrefixByPlatform?.[name] || ''
}
function manualChatSettings(profile){
  if(!Object.hasOwn(profile,'chatgpt_settings'))return {...defaults.chatgpt_settings}
  const value=profile.chatgpt_settings
  if(value===null || Array.isArray(value))return value
  return {...defaults.chatgpt_settings,...(typeof value==='object'?value:{})}
}
function normalize() {
  if (!['post','reel','story'].includes(form.placement)) form.placement='reel'
  if (isThreads.value || form.placement!=='reel' || form.post_way==='share') form.post_way='addButton'
  const kind = Number(form.content_type)
  if(isThreads.value)form.content_type=[0,1,2].includes(kind)?kind:0
  else if(kind===2)form.content_type=0
  if(!['default','square','portrait'].includes(form.post_ratio))form.post_ratio='default'
  if(!['multiline','spintax'].includes(form.caption_format))form.caption_format='multiline'
  if (isThreads.value) {
    form.ai_label = false
    form.enable_setup_cover = false
  } else form.save_draft = false
}
function switchPlatform() {
  normalize()
  loadPackages()
}
function snapshot() {
  const shared = { ...form, platform: platform.value, placement: isThreads.value ? '' : form.placement, post_way: isThreads.value ? 'addButton' : form.post_way }
  if (isThreads.value) Object.assign(shared,{add_sound:'disable',sound_name:'',custom_sound_keyword:'',enable_schedule_reels:false,trial_reel:false})
  return shared
}
const ready = ref(false)
const busy = ref(false)
const status = ref('')

function applyCommon(common) {
  launch.hook = common.before_task_script_id ?? common.before_task_custom_script_id ?? null
  launch.wait = common.before_task_wait_secs || 0
  launch.continueOnError = common.before_task_continue_on_error === true
  launch.rotate = common.rotate_proxy === true
  launch.close = common.close_app !== false
  launch.multi = common.enable_multi_account === true
  launch.method = common.switch_account_method || 'profile'
  launch.min = common.task_interval?.[0] ?? common.min_interval ?? 0
  launch.max = common.task_interval?.[1] ?? common.max_interval ?? 0
  packageSettings = common
  loadPackages()
}

onMounted(async () => {
  try {
    await manualWrites
    const saved = await invoke('load_post_profile', { group: null })
    if (brand === 'all' && saved.platform === 'threads') platform.value = 'threads'
    for (const key of fields) {
      if (saved[key] != null || (key==='chatgpt_settings' && key in saved)) form[key] = saved[key]
    }
    form.chatgpt_settings=manualChatSettings(saved)
    normalize()
    if (!['default', 'portrait', 'square'].includes(form.post_ratio)) form.post_ratio = 'default'
    if (!['multiline', 'spintax'].includes(form.caption_format)) form.caption_format = 'multiline'
    launch.tasks = Math.max(1, Math.min(9999, Math.trunc(Number(saved.tasks_per_account)) || 1))
    launch.scheduled = saved.startOption === 'scheduled'
    launch.time = saved.scheduledTime || '09:00'
    launch.source = saved.settings === 'group' ? 'group' : 'custom'
    const common = await invoke('load_launch_options') || {}
    scripts.value = (await invoke('list_warmup_scripts')) || []
    applyCommon(common)
    const access = await invoke('feed_access_status')
    if (access && typeof access.mcp==='boolean') Object.assign(external,access)
    ready.value = true
    await refreshQueue()
    plans.value = (await invoke('feed_plans')) || []
    groups.value = (await invoke('material_groups')) || []
    deviceGroups.value = await invoke('warmup_primary_groups') || {}
    if(props.initialPlan){editPlan(props.initialPlan);if(legacyDetails.value){legacyDetails.value.open=true;legacyDetails.value.scrollIntoView()}emit('plan-loaded')}
    if(props.initialTask){await copyTask(props.initialTask);emit('copied')}
  } catch (error) { status.value = String(error) }
})

const external=reactive({mcp:false,agent:true,developer_api:true})
async function saveAccess() {
  try {
    await invoke('set_feed_access', {mcp:external.mcp,agent:external.agent,developerApi:external.developer_api})
  } catch (error) {
    status.value = String(error)
    Object.assign(external, await invoke('feed_access_status'))
  }
}
const availableTags = ref([])
async function refreshTags(){availableTags.value=await invoke('post_material_tags')}
function toggleTag(tag){
  const tags=form.materials_tags.split(',').map(x=>x.trim()).filter(Boolean)
  form.materials_tags=(tags.includes(tag)?tags.filter(t=>t!==tag):[...tags,tag]).join(', ')
}
function displayedRange(key){
  const sound=key==='sound_wait_time', low=sound?5:30, high=sound?30:300
  const base=Number(form[key]) || (sound?10:30)
  const bound=suffix=>Math.min(high,Math.max(low,Number(form[key+'_'+suffix]) || base))
  return [bound('min'),bound('max')].sort((a,b)=>a-b)
}
function moveBound(key,index,event){
  const range=displayedRange(key)
  range[index]=Number(event.target.value)
  range.sort((a,b)=>a-b)
  ;[form[key+'_min'],form[key+'_max']]=range
  form[key]=Math.round((range[0]+range[1])/2)
}
const folderStats = ref(null)
const folderError = ref('')
let folderVersion = 0
function rangeChange(key, side) {
  const lo = key + '_min', hi = key + '_max'
  if (form[lo] > form[hi]) form[side === 'min' ? hi : lo] = form[key + '_' + side]
  form[key] = Math.round((form[lo] + form[hi]) / 2)
}
async function readFolder() {
  const version = ++folderVersion
  folderStats.value = null
  folderError.value = ''
  if (form.content_type === 2 || form.material_source !== 'localFolder' || !form.material_path) return
  try {
    const result = await invoke('post_folder_stats', { folderPath: form.material_path, contentType: Number(form.content_type) })
    if (version === folderVersion) folderStats.value = result
  } catch (error) { if (version === folderVersion) folderError.value = String(error) }
}
watch(() => [form.material_source, form.material_path, form.content_type], readFolder)
async function pickFolder() {
  try {
    const path = await invoke('post_folder_pick')
    if (path) form.material_path = path
  } catch (error) { folderError.value = String(error) }
}
async function resetFolder() {
  if (!window.confirm('Reset usage marks for the selected folder?')) return
  try {
    await invoke('post_folder_reset', { folderPath: form.material_path })
    await readFolder()
  } catch (error) { folderError.value = String(error) }
}

watch([platform, form, launch, selected, () => online.value.map(p => p.serial).join(",")], () => { revision++; preview.value = null }, { deep: true, flush: 'sync' })

function startTime() {
  if (!launch.scheduled) return null
  const now = new Date()
  const date = launch.date ? new Date(launch.date + 'T' + launch.time) : new Date(now)
  if (!launch.date) {
    const [hours, minutes] = launch.time.split(':').map(Number)
    date.setHours(hours, minutes, 0, 0)
    if (date <= now) date.setDate(date.getDate() + 1)
  }
  if (!Number.isFinite(date.getTime())) throw Error('Check the date and time')
  return Math.floor(date.getTime() / 1000)
}
function request() {
  return {
    context: { platform: platform.value, serials: [...selected.value], packages: [...new Set(launch.packages.split(',').map(x=>x.trim()).filter(Boolean))],
      prefix: launch.prefix.trim(), multi: launch.multi, start_at: startTime(), min_interval: launch.min, max_interval: launch.max },
    launch: { rotate_proxy:launch.rotate, before_task_custom_script_id: launch.hook, before_task_wait_secs: launch.wait, before_task_continue_on_error:launch.continueOnError, profile: { ...snapshot(), content_type:Number(form.content_type)===1?1:isThreads.value && Number(form.content_type)===2?2:0, image_count: Math.max(1, Math.trunc(Number(form.image_count)) || 1) }, group_settings: launch.source === 'group', tasks_per_account: Math.max(1, Math.min(9999, Math.trunc(Number(launch.tasks)) || 1)), switch_account_method: launch.method, close_app: launch.close },
  }
}
async function review() {
  busy.value = true
  preview.value = null
  const current = revision
  try {
    const args = request()
    if(!await launchWarnings.value.check(args.context,args.launch) || current!==revision)return
    await persist()
    if(args.launch.group_settings && !isThreads.value && form.placement==='reel'){
      args.launch.group_zero_overrides={}
    }
    const plan = await invoke('preview_feed_assignment', args)
    if (revision === current) preview.value = { ...plan, args }
  } catch (error) { status.value = String(error) }
  finally { busy.value = false }
}
const launchWarnings=ref(null)
async function enqueue() {
  const plan = preview.value
  if (!plan || busy.value || plan.errors?.length || !plan.tasks) return
  if (plan.warnings?.length && !window.confirm(plan.warnings.join('\n') + '\n Continue to create tasks?')) return
  busy.value = true
  preview.value = null
  try {
    const result = await invoke('create_feed_assignment', { ...plan.args, expected: plan.targets })
    status.value = creationSummary(result, props.phones)
    await refreshQueue()
    if(copyingTask && result.ids.length && !result.errors.length){copyingTask=false;emit('tasks')}
  } catch (error) { status.value = String(error) }
  finally { busy.value = false }
}
const queue = ref([])
const logs = ref([])
const logId = ref(null)
async function refreshQueue() {
  queue.value = ((await invoke('list_warmup_tasks')) || []).filter(t => t.script === 'post')
}
async function readLog(id, more = false) {
  try {
    if (!more || logId.value !== id) logs.value = []
    logId.value = id
    const sinceId = logs.value.at(-1)?.id || 0
    const rows = await invoke('warmup_task_log', {taskId:id, sinceId})
    if (logId.value === id) logs.value.push(...rows)
  } catch (error) { status.value = String(error) }
}
async function queueAction(action, id) {
  try {
    await invoke(action, id == null ? {script:'post'} : {id})
    await refreshQueue()
  } catch (error) { status.value = String(error) }
}
watch(()=>props.initialTask,async row=>{
  if(row && ready.value){await copyTask(row);emit('copied')}
})
let copyingTask=false
async function copyTask(task) {
  copyingTask=true
  try {
    const saved = await invoke('load_post_profile', {group:null}) || {}
    const raw = await copyParameters(invoke,task)
    const snapshot = raw || {}
    const profile = snapshot.profile || snapshot
    platform.value = task.platform || snapshot.platform || snapshot.selectedPlatform || platform.value
    editingSlot.value=false
    editGroup.value = null
    for (const key of fields) form[key] = profile[key] ?? saved[key] ?? defaults[key]
    form.chatgpt_settings=Object.hasOwn(profile,'chatgpt_settings')?profile.chatgpt_settings:manualChatSettings(saved)
    normalize()
    if (!['portrait','square','default'].includes(form.post_ratio)) form.post_ratio = 'default'
    if (!['spintax','multiline'].includes(form.caption_format)) form.caption_format = 'multiline'
    launch.packages = Array.isArray(snapshot.official_packages) ? snapshot.official_packages.join(',') : launch.packages
    launch.prefix = snapshot.clone_package_prefix ?? snapshot.expand_prefix ?? launch.prefix
    launch.rotate = snapshot.rotate_proxy ?? launch.rotate
    launch.close = snapshot.close_app ?? launch.close
    launch.method = snapshot.switch_account_method ?? launch.method
    launch.multi = snapshot.enable_multi_account ?? launch.multi
    launch.source = snapshot.settings ?? saved.settings ?? 'custom'
    launch.tasks = Math.max(1, Math.min(9999, Math.trunc(Number(snapshot.tasks_per_account ?? saved.tasks_per_account)) || 1))
    if (Object.hasOwn(snapshot,'before_task_custom_script_id')) {
      launch.hook = snapshot.before_task_custom_script_id
      launch.wait = hookWait(snapshot.before_task_wait_secs)
      launch.continueOnError = !!snapshot.before_task_continue_on_error
    }
    if ('min_interval' in snapshot || 'max_interval' in snapshot) {
      launch.min = Number(snapshot.min_interval ?? 0)
      launch.max = Number(snapshot.max_interval ?? 0)
    }
    launch.scheduled = saved.startOption === 'scheduled'
    launch.time = saved.scheduledTime || '09:00'
    launch.date = ''
    if (typeof snapshot.start_time === 'string') {
      const schedule=copySchedule(snapshot.start_time)
      launch.scheduled=schedule.scheduled
      if(schedule.date)launch.date=schedule.date
      if(schedule.time)launch.time=schedule.time
    }
    if(task.serial){
      const real=task.serial.trim(),known=props.phones.find(p=>p.real_serial===real || p.serial===real)
      selected.value=known?[known.serial]:props.phones.length?[]:[real]
    }
    status.value = 'Task settings are open for copying'
  } catch (error) { status.value = String(error) }
}
const scripts = ref([])
const groups = ref([])
const deviceGroups = ref({})
async function assignGroup(serial) {
  try {
    await invoke('warmup_set_primary_group', {serial, group: editGroup.value})
    deviceGroups.value = await invoke('warmup_primary_groups') || {}
  } catch (error) { status.value = String(error) }
}
const editGroup = ref(null)
const autoPublish=ref(false), publishTimes=ref('')
let groupRequest=0
const plans = ref([])
const week = reactive({ id:null, name:'', enabled:true, days:[1,2,3,4,5,6,7], times:'09:00', low:0, high:0 })
const weekdays=['pn','Watt','Sir','Wh','Pt','SB','s']
let loadedGroup = null
let groupWrites = Promise.resolve()
let pendingManual=null
let manualTimer
let loadingProfile=false
function manualSnapshot(){
  return {...snapshot(),tasks_per_account:launch.tasks,startOption:launch.scheduled?'scheduled':'now',scheduledTime:launch.time,settings:launch.source}
}
function saveManual(changes){
  const pending=manualWrites.then(()=>invoke('save_post_profile',{group:null,changes}))
  manualWrites=pending.catch(error=>{status.value=String(error)})
  return pending
}
function flushManual(){
  clearTimeout(manualTimer)
  const changes=pendingManual
  pendingManual=null
  return changes?saveManual(changes):manualWrites
}
onBeforeUnmount(()=>{flushManual().catch(()=>{})})
function writeGroup(group) {
  const changes={...snapshot(),official_packages:launch.packages.split(',').map(x=>x.trim()).filter(Boolean),
    clone_package_prefix:launch.prefix.trim(),task_interval:[launch.min,launch.max], min_interval:launch.min,max_interval:launch.max,
    rotate_proxy:launch.rotate,close_app:launch.close,switch_account_method:launch.method,before_task_custom_script_id:launch.hook,
    before_task_wait_secs:launch.wait,before_task_continue_on_error:launch.continueOnError,
    enable_multi_account:launch.multi,title:form.captions,publish_type:form.content_type,
    auto_publish:Number(autoPublish.value),publish_start_time:publishTimes.value.split(/[,\s]+/).filter(Boolean).join(',')}
  const pending=groupWrites.then(()=>invoke('save_post_profile',{group,changes}))
  groupWrites=pending.catch(error=>{status.value=String(error)})
  return pending
}
watch([form,launch,platform,autoPublish,publishTimes],()=>{
  if(editingSlot.value)return
  if(loadedGroup!=null && loadedGroup===editGroup.value) writeGroup(loadedGroup)
  if(ready.value && !loadingProfile && editGroup.value==null && !isThreads.value && form.placement==='reel'){
    pendingManual=manualSnapshot()
    clearTimeout(manualTimer)
    manualTimer=setTimeout(()=>flushManual().catch(()=>{}),400)
  }
},{deep:true})
async function loadGroup() {
  editingSlot.value=false
  loadingProfile=true
  loadedGroup=null
  try {
    const version=++groupRequest
    await Promise.all([groupWrites,flushManual()])
    const data=await invoke('load_post_profile',{group:editGroup.value})
    if(version!==groupRequest) return
    if (brand === 'all' && ['threads','instagram'].includes(data.platform)) { platform.value=data.platform; loadPackages() }
    if(editGroup.value!=null){
      const row=groups.value.find(g=>g.id===editGroup.value)||{}
      delete data.title
      delete data.publish_type
      for(const key of ['auto_publish','publish_start_time','post_way','sound_name','custom_sound_keyword','content_type','image_count','add_sound','sound_wait_time','upload_wait_time','origin_sound_volume','add_sound_volume','sound_wait_time_min','sound_wait_time_max','upload_wait_time_min','upload_wait_time_max','ai_label','captions','caption_format','material_source','material_path','materials_tags','placement','publish_type','title']){
        if(row[key]!=null && !(key==='custom_sound_keyword' && !row[key] && data[key]))data[key]=row[key]
      }
    }
    if(editGroup.value!=null){
      if(Array.isArray(data.official_packages)) launch.packages=data.official_packages.join(',')
      launch.prefix=data.clone_package_prefix ?? launch.prefix
      launch.min=data.min_interval ?? data.task_interval?.[0] ?? 0
      launch.max=data.max_interval ?? data.task_interval?.[1] ?? 0
      launch.rotate=data.rotate_proxy ?? false
      launch.close=data.close_app ?? launch.close
      launch.method=data.switch_account_method ?? launch.method
      launch.hook=data.before_task_custom_script_id ?? null
      launch.wait=data.before_task_wait_secs ?? 0
      launch.continueOnError=data.before_task_continue_on_error ?? false
    }
    if(editGroup.value==null){
      const common=await invoke('load_launch_options') || {}
      if(version!==groupRequest)return
      applyCommon(common)
      launch.tasks=Math.max(1,Math.min(9999,Math.trunc(Number(data.tasks_per_account)) || 1))
      launch.source=data.settings==='group' ? 'group' : 'custom'
      launch.scheduled=data.startOption==='scheduled'
      launch.time=data.scheduledTime || '09:00'
      launch.date=''
    }
    autoPublish.value=!!Number(data.auto_publish)
    publishTimes.value=data.publish_start_time || ''
    if(editGroup.value!=null) launch.multi=data.enable_multi_account ?? true
    if (data.title!=null && editGroup.value!=null) data.captions=data.title
    if (data.publish_type!=null && editGroup.value!=null) data.content_type=data.publish_type
    for (const key of fields) form[key] = key==='chatgpt_settings' && key in data?data[key]:data[key] ?? defaults[key]
    form.chatgpt_settings=editGroup.value==null?manualChatSettings(data):
      (data.chatgpt_settings==null?{...defaults.chatgpt_settings}:manualChatSettings(data))
    normalize()
    await nextTick()
    if(version===groupRequest){loadedGroup=editGroup.value;loadingProfile=false}
  } catch (error) { status.value = String(error) }
}
const editingSlot=ref(false)
const weekSlots = ref([])
const activeSlot = ref(0)

function captureSlot() {
  const {context, launch: args} = request()
  args.profile=Object.fromEntries(Object.entries(args.profile).filter(([key])=>slotFields.includes(key)||key==='platform'))
  return {
    days: [...week.days], times: [...new Set(week.times.split(/[,\s]+/).filter(Boolean))],
    initial_delay_min: week.low, initial_delay_max: week.high, context, launch: args
  }
}

function showSlot(slot) {
  loadedGroup=null
  week.days = [...slot.days]
  week.times = slot.times.join(', ')
  week.low = slot.initial_delay_min
  week.high = slot.initial_delay_max
  const {launch: args, context: ctx} = slot
  platform.value = ctx.platform || 'instagram'
  editingSlot.value=true
  for(const key of fields) form[key]=slotFields.includes(key) && Object.hasOwn(args.profile,key)?args.profile[key]:slotDefaults[key]
  normalize()
  selected.value = [...ctx.serials]
  Object.assign(launch, {
    multi: ctx.multi, rotate:!!args.rotate_proxy, close: args.close_app, method: args.switch_account_method,
    min: ctx.min_interval, max: ctx.max_interval, prefix: ctx.prefix, packages: ctx.packages.join(','),
    source: args.group_settings ? 'group' : 'custom', tasks: args.tasks_per_account,
    hook: args.before_task_custom_script_id, wait: args.before_task_wait_secs,
    continueOnError: args.before_task_continue_on_error
  })
}

function changeSlot(index) {
  weekSlots.value[activeSlot.value] = captureSlot()
  activeSlot.value = index
  if (!weekSlots.value[index]) {
    const slot = captureSlot()
    slot.launch.profile = {...slotDefaults}
    weekSlots.value[index] = slot
  }
  showSlot(weekSlots.value[index])
}

function removeSlot() {
  weekSlots.value.splice(activeSlot.value, 1)
  activeSlot.value = Math.max(0, activeSlot.value - 1)
  showSlot(weekSlots.value[activeSlot.value])
}

async function saveWeek() {
  try {
    weekSlots.value[activeSlot.value] = captureSlot()
    const [base, ...slots] = weekSlots.value
    week.id = await invoke('save_feed_plan', {plan: {
      id: week.id, name: week.name.trim(), enabled: week.enabled, group_id: editGroup.value, ...base, slots
    }})
    plans.value = await invoke('feed_plans')
    status.value = 'Schedule retained'
  } catch (error) { status.value = String(error) }
}

function editPlan(plan) {
  week.id = plan.id
  week.name = plan.name
  week.enabled = plan.enabled
  editGroup.value = plan.group_id
  weekSlots.value = [plan, ...(plan.slots || [])]
  activeSlot.value = 0
  showSlot(plan)
}

async function newPlan() {
  week.id = null
  week.name = ''
  weekSlots.value = []
  activeSlot.value = 0
  await loadGroup()
}

async function persist() {
  if(editingSlot.value){await flushManual();return}
  if ((editGroup.value != null || launch.source !== 'group') && isThreads.value && form.content_type === 2 && !form.captions.trim())
    throw Error('Text publication requires a signature')
  if(editGroup.value!=null){
    const times=publishTimes.value.split(/[,\s]+/).filter(Boolean)
    if(autoPublish.value && !times.length) throw Error('Specify the time of publication of the group')
    if(times.some(t=>!/^([01]\d|2[0-3]):[0-5]\d$/.test(t))) throw Error('Specify the time in the format ChCh:MM')
    const {context,launch:args}=request()
    const group=editGroup.value
    const old=plans.value.find(p=>p.id===-group)
    if(autoPublish.value || old){
      await invoke('save_feed_plan',{plan:{id:-group,name:'Publications of the group',enabled:autoPublish.value,
        days:[1,2,3,4,5,6,7],times:times.length?times:old.times,initial_delay_min:0,initial_delay_max:0,
        context,launch:args,group_id:group}})
      plans.value=await invoke('feed_plans')
    }
    await writeGroup(group)
    return
  }
  const common=await invoke('load_launch_options') || {}
  await invoke('save_launch_options',{changes:{
    enable_multi_account:launch.multi, switch_account_method:launch.method, rotate_proxy:launch.rotate, close_app:launch.close, task_interval:[launch.min,launch.max],
    officialPackagesByPlatform:{...common.officialPackagesByPlatform,[platform.value]:launch.packages.split(',').map(x=>x.trim()).filter(Boolean)},
    clonePackagePrefixByPlatform:{...common.clonePackagePrefixByPlatform,[platform.value]:launch.prefix.trim()},
    before_task_script_id:launch.hook, before_task_wait_secs:launch.wait, before_task_continue_on_error:launch.continueOnError
  }})
  packageSettings = await invoke('load_launch_options') || {}
  pendingManual=manualSnapshot()
  await flushManual()
}
async function save() {
  busy.value = true
  try {
    await persist()
    status.value = 'Settings saved'
  } catch (error) { status.value = String(error) }
  finally { busy.value = false }
}
</script>

<template>
  <section class="feed-post">

    <TaskLaunchWarnings :version="()=>revision" ref="launchWarnings" :phones="phones" @devices="emit('devices')" @notice="status=$event" />
    <h1>{{isThreads ? 'Posting on Threads' : 'Post on Instagram feed'}}</h1>
    <label v-if="brand === 'all'">Platform <select aria-label="Platform" v-model="platform" @change="switchPlatform"><option value="instagram">Instagram</option><option value="threads">Threads</option></select></label>
    <form @submit.prevent="save" @input="status = ''">
      <fieldset :disabled="!ready || busy">
        <legend>Materials</legend>
        <label>Editable profile <select v-model="editGroup" @change="loadGroup"><option :value="null">Manually</option><option v-for="g in groups" :value="g.id" :key="g.id">{{g.name}}</option></select></label>
        <template v-if="editGroup!=null">
          <div v-for="phone in online" :key="phone.serial">
            <span>{{phone.model || phone.serial}}</span>
            <button type="button" :disabled="deviceGroups[phone.serial]===editGroup" @click="assignGroup(phone.serial)">
              {{deviceGroups[phone.serial]===editGroup ? 'In this group' : 'Appoint a team'}}
            </button>
          </div>
          <label><input type="checkbox" v-model="autoPublish">Publish by group time</label>
          <label v-if="autoPublish">Time of publication of the group <input v-model="publishTimes" placeholder="09:00, 18:00"></label></template>
        <template v-if="editGroup != null || launch.source !== 'group'">
        <label v-if="!isThreads">Placement <select v-model="form.placement"><option value="reel">Reel</option><option value="post">Post on tape</option><option value="story">History</option></select></label>
        <label v-if="!isThreads && form.placement==='reel'">Sign-in <select v-model="form.post_way"><option value="addButton">Through +</option><option value="useSound">Use sound</option></select></label>
        <label v-if="!isThreads && form.post_way==='useSound'">Sound name or reference <input v-model="form.sound_name"></label>
        <label>Type <select aria-label="Type" v-model="form.content_type"><option :value="!isThreads && form.placement==='reel' ? '0' : 0">Video</option><option :value="!isThreads && form.placement==='reel' ? '1' : 1">Images</option><option v-if="isThreads" :value="2">Text only</option></select></label>
        <label v-if="Number(form.content_type) === 1">Number of images <input type="number" v-model.number="form.image_count" min="1" required></label>
        <template v-if="form.content_type !== 2">
        <label>Source <select v-model="form.material_source"><option value="materialLibrary">Media library</option><option value="localFolder">Mac folder</option></select></label>
        <label v-if="form.material_source === 'materialLibrary'">Comma tags <input v-model="form.materials_tags"></label>
        <details v-if="form.material_source === 'materialLibrary' && !isThreads && form.placement==='reel'" @toggle="e=>{if(e.target.open)refreshTags().catch(error=>status=String(error))}"><summary>Select tags</summary><label v-for="tag in availableTags" :key="tag"><input type="checkbox" :checked="form.materials_tags.split(',').map(t=>t.trim()).includes(tag)" @change="toggleTag(tag)">{{tag}}</label></details>
        <template v-if="form.material_source !== 'materialLibrary'">
          <label>Path to the folder <input v-model="form.material_path" required></label>
          <button type="button" @click="pickFolder">Select a folder…</button>
          <div v-if="folderStats">
            Total {{folderStats.total}} • Used {{folderStats.used}} • Remains {{folderStats.remaining}}
            <button type="button" :disabled="folderStats.used === 0" @click="resetFolder">Reset usage marks</button>
            <p v-if="folderStats.remaining === 0">The materials are over</p>
            <p v-else-if="folderStats.remaining <= 5">There's not much material left</p>
            <div v-for="folder in folderStats.folders" :key="folder.name">
              {{folder.name || 'Root folder'}} · {{folder.remaining}} of {{folder.total}}
            </div>
          </div>
          <span v-if="folderError" role="alert">{{folderError}}</span>
        </template>
        <label><input type="checkbox" v-model="form.mark_material_used"> Note the material used</label>
        </template>
        </template>
      </fieldset>
      <fieldset v-if="editGroup != null || launch.source !== 'group'" :disabled="!ready || busy">
        <legend>Publish</legend>
        <label v-if="!isThreads && form.placement==='post'">Staffing <select v-model="form.post_ratio"><option value="default">Reference</option><option value="portrait">Portrait 3:4</option><option value="square">Square 1:1</option></select></label>
        <template v-if="!isThreads && form.placement==='story'">
          <label>Sticker link <input type="url" v-model="form.story_link"></label>
          <label v-if="form.story_link">Text of reference <input v-model="form.story_link_text"></label>
        </template>
        <template v-if="!isThreads && ['story','reel'].includes(form.placement)">
          <template v-if="form.add_sound==1 || form.add_sound==='custom' || form.post_way==='useSound'">
            <label>Loudness of the original <input type="range" min="0" max="100" step="25" v-model.number="form.origin_sound_volume"></label>
            <label>Loudness of sound <input type="range" min="0" max="100" step="25" v-model.number="form.add_sound_volume"></label>
          </template>
          <label v-if="form.post_way!=='useSound' && form.add_sound==='custom'">Keyword of sound <input v-model="form.custom_sound_keyword"></label>
        </template>
        <template v-if="!isThreads && form.placement==='reel'">
          <label><input type="checkbox" v-model="form.trial_reel"> Trial Reel</label>
          <label><input type="checkbox" v-model="form.enable_schedule_reels"> Schedule on Instagram</label>
          <label v-if="form.enable_schedule_reels">Date and time of publication <input type="datetime-local" v-model="form.schedule_reels_time"></label>
          <p v-if="form.enable_schedule_reels && !form.schedule_reels_time">Without a date, Instagram will send Reel straight away.</p>
        </template>
        <label>Signature format <select v-model="form.caption_format"><option value="multiline">By the lines</option><option value="spintax">Spintax</option></select></label>
        <label>Signatures <textarea v-model="form.captions" rows="4"></textarea></label>
        <CommentCompose v-model="form.captions" :platform="platform" :field="'caption_'+form.caption_format" />
        <p v-if="form.captions.includes('##')">Two ## characters are only supported on TikTok.</p>
        <p v-if="form.caption_format==='spintax' && form.captions.includes('###')">In spintax format, use Enter instead of ### to move a line.</p>
        <template v-if="!isThreads && form.placement==='reel'">
          <template v-for="key in ['sound_wait_time','upload_wait_time']" :key="key">
            <label v-for="(value,index) in displayedRange(key)" :key="index">Waiting {{key==='sound_wait_time'?'sound':'loading'}} {{index?'before':'from'}} {{value}} s
              <input type="range" :min="key==='sound_wait_time'?5:30" :max="key==='sound_wait_time'?30:300" :step="key==='sound_wait_time'?1:30" :value="value" @input="e=>moveBound(key,index,e)">
            </label>
          </template>
        </template>
        <label v-if="!isThreads && form.placement!=='reel'">Expectation of sound from, with <input type="number" min="5" max="30" v-model.number="form.sound_wait_time_min" @change="rangeChange('sound_wait_time','min')"></label>
        <label v-if="!isThreads && form.placement!=='reel'">Waiting for sound before, with <input type="number" min="5" max="30" v-model.number="form.sound_wait_time_max" @change="rangeChange('sound_wait_time','max')"></label>
        <label v-if="!isThreads && form.placement!=='reel'">Waiting to load from, with <input type="number" min="30" max="300" v-model.number="form.upload_wait_time_min" @change="rangeChange('upload_wait_time','min')"></label>
        <label v-if="!isThreads && form.placement!=='reel'">Waiting to load before, with <input type="number" min="30" max="300" v-model.number="form.upload_wait_time_max" @change="rangeChange('upload_wait_time','max')"></label>
        <label><input type="checkbox" v-model="form.ai_label"> Label AI</label>
        <label v-if="isThreads"><input type="checkbox" v-model="form.save_draft"> Save the draft</label>
        <label v-else><input type="checkbox" v-model="form.enable_setup_cover"> Customize the cover</label>
      </fieldset>
      <fieldset :disabled="!ready || busy">
        <legend>Launch</legend>
        <label v-for="phone in online" :key="phone.serial"><input type="checkbox" v-model="selected" :value="phone.serial">{{phone.model}} · {{phone.serial}}</label>
        <p v-if="!online.length">No connected devices</p>
        <label>Settings <select v-model="launch.source"><option value="custom">Own</option><option value="group">From the device group</option></select></label>
        <label v-if="launch.source !== 'group'">Task on the account <input type="number" v-model.number="launch.tasks" min="1" max="9999" required></label>
        <label>Interval from, min <input type="number" v-model.number="launch.min" min="0" :max="launch.max" required></label>
        <label>Interval before, min <input type="number" v-model.number="launch.max" :min="launch.min" max="1440" required></label>
        <label>Official packages <input v-model="launch.packages"></label>
        <label>Clone prefix <input v-model="launch.prefix"></label>
        <label><input type="checkbox" v-model="launch.multi"> Multiple accounts</label>
        <label v-if="launch.multi">Switching accounts <select v-model="launch.method"><option value="profile">Through profile</option><option value="settings">Through settings</option></select></label>
        <label>Pre-task script <select v-model="launch.hook"><option :value="null">No script</option><option v-for="script in scripts.filter(s=>s.enabled)" :key="script.id" :value="script.id">{{script.name}}</option></select></label>
        <template v-if="launch.hook"><label>Waiting after the script, with <input type="number" min="0" max="600" v-model.number="launch.wait"></label><label><input type="checkbox" v-model="launch.continueOnError">Continue with script error</label></template>
        <label><input type="checkbox" v-model="launch.rotate"> Request a change of IP before the task</label>
        <label><input type="checkbox" v-model="launch.close"> Close app when the task ends</label>
        <label><input type="checkbox" v-model="launch.scheduled"> Schedule time</label>
        <template v-if="launch.scheduled"><label>Date <input type="date" v-model="launch.date"></label><label>Time <input type="time" v-model="launch.time" required></label></template>
      </fieldset>
      <button type="button" :disabled="!ready || busy || !selected.length" @click="review">Launch preview</button>
      <div v-if="preview">
        <p>The challenge is to: {{preview.tasks}}</p>
        <p v-if="preview.first_due">First assignment {{new Date(preview.first_due*1000).toLocaleString('en-US')}} · last {{new Date(preview.last_due*1000).toLocaleString('en-US')}}</p>
        <p>Implementers {{preview.targets.length}} • Account tasks {{preview.args.launch.tasks_per_account}}</p>
        <p v-for="(count,serial) in preview.per_device" :key="serial">{{serial}} • Tasks {{count}}</p>
        <p v-for="error in preview.errors" :key="error" role="alert">{{error}}</p>
        <p v-for="warning in preview.warnings" :key="warning" role="alert">{{warning}}</p>
        <div v-for="(target,i) in preview.targets" :key="i">{{target.serial}} · {{target.package}} · {{target.username || 'Current account'}}</div>
        <button type="button" :disabled="busy || !preview.tasks || !!preview.errors?.length" @click="enqueue">Create the tasks of publication</button>
      </div>
      <button :disabled="!ready || busy">Save settings</button>
      <span role="status" style="white-space: pre-line">{{status}}</span>
    </form>
    <details><summary>Software access to publication</summary>
      <label><input type="checkbox" v-model="external.mcp" @change="saveAccess">Enable local MCP</label>
      <label><input type="checkbox" v-model="external.developer_api" @change="saveAccess">Enable local REST API</label>
      <label><input type="checkbox" v-model="external.agent" @change="saveAccess">Auto-start publication tasks</label>
    </details>
    <details ref="legacyDetails"><summary>Weekly calendar of publications</summary>
      <label>Title: <input v-model="week.name"></label>
      <div>
        <button v-for="(_,i) in weekSlots.length ? weekSlots : [null]" :key="i" type="button"
          :aria-pressed="activeSlot===i" @click="changeSlot(i)">Slot {{i+1}}</button>
        <button type="button" @click="changeSlot(Math.max(1,weekSlots.length))">Add a slot</button>
        <button v-if="weekSlots.length>1" type="button" @click="removeSlot">Remove the selected slot</button>
      </div>
      <label>Launch time <input v-model="week.times" placeholder="09:00, 18:00"></label>
      <label v-for="(day,i) in weekdays" :key="day"><input type="checkbox" v-model="week.days" :value="i+1">{{day}}</label>
      <label>Initial delay from, min <input type="number" min="0" max="1440" v-model.number="week.low"></label>
      <label>Initial delay to, uh, min <input type="number" :min="week.low" max="1440" v-model.number="week.high"></label>
      <label><input type="checkbox" v-model="week.enabled"> Schedule included</label>
      <button type="button" :disabled="!selected.length" @click="saveWeek">Keep the schedule</button>
      <button v-if="week.id" type="button" @click="newPlan">New timetable</button>
      <button v-for="plan in plans.filter(p=>p.id>0)" :key="plan.id" type="button" @click="editPlan(plan)">{{plan.name || plan.times.join(', ')}}</button>
    </details>
    <section aria-label="Publication queue">
      <h2>Publication queue</h2>
      <button type="button" @click="emit('tasks')">All tasks</button>
      <button type="button" @click="refreshQueue().catch(e=>status=String(e))">Update the queue</button>
      <button v-if="queue.some(t=>t.state==='failed')" type="button" @click="queueAction('retry_all_warmup_tasks')">Repeat all failures</button>
      <article v-for="task in queue" :key="task.id">
        <p>#{{task.id}} · {{task.serial}} · {{new Date(task.due*1000).toLocaleString('en-US')}} · {{task.message || task.state}}</p>
        <button type="button" @click="readLog(task.id)">Log</button>
        <button v-if="task.state==='uncertain'" type="button" @click="emit('tasks')">Decide on the tasks</button>
        <button v-else type="button" @click="copyTask(task)">Duplicate</button>
        <button v-if="['running','pending'].includes(task.state)" type="button" @click="queueAction('cancel_warmup_task',task.id)">Stop</button>
        <button v-if="['failed','cancelled'].includes(task.state)" type="button" @click="queueAction('retry_warmup_task',task.id)">Retry</button>
      </article>
      <section v-if="logId !== null"><h3>Journal of Task #{{logId}}</h3>
        <p v-for="row in logs" :key="row.id">{{row.message}}</p>
        <button type="button" @click="readLog(logId,true)">Load more log entries</button>
      </section>
    </section>
  </section>
</template>

<style scoped>
.feed-post { max-width: 760px; padding: 20px; }
fieldset { display: grid; gap: 12px; margin-bottom: 16px; }
label { display: flex; align-items: center; gap: 12px; }
textarea { flex: 1; }
</style>
