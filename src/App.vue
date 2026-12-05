<script setup>
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch, nextTick } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, emit as emitEvent } from '@tauri-apps/api/event'
import DisplaySettings from './DisplaySettings.vue'
import PhoneScreen from './PhoneScreen.vue'
import PhoneTools from './PhoneTools.vue'
import DeviceDiagnostic from './DeviceDiagnostic.vue'
import DeviceApplications from './DeviceApplications.vue'
import DeviceCommands from './DeviceCommands.vue'
import SuperMarketing from './SuperMarketing.vue'
const superMarketing=ref(null)
const deviceCommands=ref(null)
const deviceApplications=ref(null)
const deviceDiagnostic=ref(null)
import Warmup from './Warmup.vue'
import RotationSettings from './RotationSettings.vue'
const rotationSettings=ref(null)
import WorkProfileSettings from './WorkProfileSettings.vue'
const workProfileSettings = ref(null)
const profileSelection = ref([])
const selectedProfilePhones = computed(() => profileSelection.value
  .map(id => phones.value.find(phone => (phone.real_serial || phone.serial) === id))
  .filter(Boolean))
const ocrEnabled=ref(false)
async function saveOcr(){
  try { await invoke('save_launch_options',{changes:{ocr_fallback_enabled:ocrEnabled.value}}) }
  catch(e){ocrEnabled.value=!ocrEnabled.value;error.value=String(e)}
}
import TaskCopy from './TaskCopy.vue'
import AccountProfile from './AccountProfile.vue'
import DeleteReels from './DeleteReels.vue'
const deleteReels = ref(null)
import CustomScripts from './CustomScripts.vue'
const customScripts = ref(null)
function runDeviceScript(id, event) {
  event.currentTarget.closest('details')?.removeAttribute('open')
  customScripts.value?.openById(id)
}
const scriptPlatforms = computed(() => [instagramAvailable ? 'instagram' : null, threadsAvailable ? 'threads' : null].filter(Boolean))
import { targetApp } from './warmupPlatforms'
const accountProfile = ref(null)
const boostComments = ref(null)
const threadsMessages = ref(null)
function openThreadsMessages(selection,row) {
  threadsMessages.value.open(selection,row,'threads').catch(e => showNotice(String(e),4000))
}
function openBoostComments(platform, selection, row) {
  boostComments.value.open(selection, row, platform).catch(e => showNotice(String(e),4000))
}
const threadsAvailable = targetApp() !== 'instagram'
const instagramAvailable = targetApp() !== 'threads'
function editAccountProfile(platform, selection, row) {
  accountProfile.value.open(selection, row, platform).catch(e => showNotice(String(e), 4000))
}
import {scriptLabel} from './taskPresentation'
import Tasks from './Tasks.vue'
const statsModal=ref(null),statsModalOpen=ref(false)
const taskModal=ref(null),taskModalOpen=ref(false)
const taskPage = ref(null), taskCounts = ref([0,0,0,0]), duplicate = ref(null), otherCopy = ref(null)
const deviceGroups=ref({}),overviewPlatform=ref(''),overview=ref({counts:[0,0,0,0],running:[],failed_by_script:[]}),workerSerials=ref([]),deviceNotice=ref('')
function overviewDeviceLabel(serial){
  const key=phones.value.find(p=>p.real_serial===serial || p.serial===serial)?.key
  return key==null ? serial : '#'+key
}
function runningDuration(start){
  if(!start)return ''
  const seconds=Math.floor(overviewClock.value/1000-start)
  if(seconds<0 || !Number.isFinite(seconds))return ''
  const clock=[Math.floor(seconds/60)%60,seconds%60].map(v=>String(v).padStart(2,'0')).join(':')
  return seconds>=3600?Math.floor(seconds/3600)+':'+clock:clock
}
const runningJobs=computed(()=>overview.value.running.filter(r=>!overviewPlatform.value||r.platform===overviewPlatform.value))
const overviewClock=ref(Date.now()), overviewDaily=ref([])
let statusReloadTimer, clockId, noticeId, overviewTimer, overviewRequest=0
async function refreshOverview(){
  const revision=++overviewRequest
  const platform=overviewPlatform.value
  const [value,stats]=await Promise.all([invoke('task_overview',{platform:platform||null}),invoke('get_dashboard_stats',{range:'7d',platform:platform||null})])
  if(revision!==overviewRequest)return
  overviewDaily.value=stats?.daily || []
  overviewClock.value=Date.now()
  if(value?.counts && platform===overviewPlatform.value)overview.value=value
  const active=await invoke('warmup_active')
  if(revision===overviewRequest && Array.isArray(active))workerSerials.value=active
}
watch(overviewPlatform,()=>refreshOverview().catch(e=>error.value=String(e)))
const queueOptions=reactive({auto_retry:false,auto_pause_blocked:false,max_retry_count:3,random_order:false})
async function loadQueueOptions(){try{Object.assign(queueOptions,await invoke('warmup_queue_options'))}catch(e){error.value=String(e)}}
async function saveQueueOptions(){try{await invoke('set_warmup_queue_options',{options:{...queueOptions}})}catch(e){error.value=String(e);await loadQueueOptions()}}
function showNotice(message,duration=2000){
  deviceNotice.value=message
  clearTimeout(noticeId)
  noticeId=setTimeout(()=>deviceNotice.value='',duration)
}
async function stopSelected(serials){
  try{
    await invoke('stop_tasks',{serials})
    showNotice('Stop team sent in')
    await readCounts()
  } catch(e){showNotice(String(e),2500)}
}
let previousRevision=-1
let taskPoll, polling = false, taskDisposed = false, countPending=false
const taskListeners=[]
const retryingOverview=ref(false)
async function retryOverview(){
  if(retryingOverview.value)return
  retryingOverview.value=true
  try{
    const count=await invoke('retry_all_tasks')
    showNotice(count?'Back in line: '+count:'No task to repeat',2500)
    await readCounts()
  }catch(e){showNotice(String(e),2500)}
  finally{retryingOverview.value=false}
}
async function readCounts(){
  if (polling){countPending=true;return}
  polling=true
  try {
    const counts=await invoke('task_counts')
    if(!Array.isArray(counts))return
    if(counts[0]!==previousRevision){
      await refreshOverview()
      previousRevision=counts[0]
    }
    taskCounts.value=counts
  } catch(e){if(section.value==='tasks')error.value=String(e)}
  finally {polling=false;if(countPending&&!taskDisposed){countPending=false;queueMicrotask(readCounts)}}
}
function scheduleLabel(row){
  if(row.status==='done')return row.issue?'Partially supplied':'Queued'
  if(row.status==='failed')return 'Couldn\'t put a line in'
  if(row.status==='missed')return 'Skipped'
  const now=new Date(overviewClock.value), [h,m]=row.time.split(':').map(Number)
  const delta=h*60+m-now.getHours()*60-now.getMinutes()
  return delta>0&&delta<=120?'Through '+delta+' min':'Waiting'
}
onMounted(async()=>{
  taskListeners.push(await listen('NOTIFY',e=>{if(e.payload?.message)showNotice(e.payload.message,e.payload.timeout||2000)}))
  taskListeners.push(await listen('schedule_template_triggered',()=>{previousRevision=-1;readCounts()}))
  taskListeners.push(await listen('run_custom_script',e=>customScripts.value?.openById(e.payload?.id)))
  for(const name of ['tasks_changed','reload_tasks','reload_running_tasks','warmup_finished']){
    taskListeners.push(await listen(name,()=>{if(name==='reload_running_tasks'||name==='warmup_finished')previousRevision=-1;readCounts()}))
  }
  for(const name of ['navigateToTasks','open-tasks']){
    taskListeners.push(await listen(name,e=>openTasks(name==='navigateToTasks'?undefined:e.payload?.status)))
  }
  let lastStatusReload=0
  const reload=()=>{lastStatusReload=Date.now();emitEvent('reload_tasks',{})}
  taskListeners.push(await listen('task_status', e=>{
    const {serial,status}=e.payload || {}
    if(!serial)return
    const phone=phones.value.find(p=>p.serial===serial || p.real_serial===serial)
    if(phone)phone.task_status=status
    workerSerials.value=workerSerials.value.filter(s=>s!==serial)
    if(status===1)workerSerials.value.push(serial)
    emitEvent('device_status_updated',{serial,status})
    const delay=1000-(Date.now()-lastStatusReload)
    clearTimeout(statusReloadTimer)
    if(delay<=0)reload()
    else statusReloadTimer=setTimeout(reload,delay)
  }))
  taskListeners.push(await listen('task_count_update', e=>{
    const entries=e.payload?.data
    if(!Array.isArray(entries)) return
    const count=status=>Number(entries.find(item=>Number(item.status)===status)?.count || 0)
    taskCounts.value=[taskCounts.value[0],count(0),count(1),count(3)]
  }))
  taskListeners.push(await listen('navigateTo',e=>{if(e.payload?.view==='tasks')openTasks()}))
  taskListeners.push(await listen('showDialog',async e=>{if(e.payload?.name==='dashboard'){statsModalOpen.value=true;await nextTick();if(!statsModal.value.open)statsModal.value.showModal()}
    if(e.payload?.name==='tasks'){taskModalOpen.value=true;await nextTick();if(!taskModal.value.open)taskModal.value.showModal()}}))
  taskListeners.push(await listen('closeDialog',()=>{taskModal.value?.close();statsModal.value?.close()}))
  overviewTimer=setInterval(()=>{if(section.value==='devices')refreshOverview().catch(console.error)},30000)
  clockId=setInterval(()=>{if(section.value==='devices')overviewClock.value=Date.now()},1000)
  await readCounts()
})
onMounted(loadQueueOptions)
onBeforeUnmount(()=>{taskDisposed=true;clearTimeout(statusReloadTimer);clearTimeout(taskPoll);clearTimeout(noticeId);clearInterval(clockId);clearInterval(overviewTimer);taskListeners.forEach(off=>off())})
function openTasks(status){
  if(section.value==='tasks'){
    nextTick(()=>{window.scrollTo(0,scrollPositions.get('tasks') || 0);emitEvent('viewChanged','tasks')})
  }
  section.value='tasks'
  if(status!==undefined)nextTick(()=>taskPage.value?.selectStatus(status))
}
let selectionBeforeTaskDevice=null
function selectTaskDevice(phone){
  if(!phone?.real_serial)return
  taskModal.value?.close()
  if(!opened.value)selectionBeforeTaskDevice=profileSelection.value.length>1?[...profileSelection.value]:[]
  profileSelection.value=[phone.real_serial];section.value='devices';openScreen(phone)
}
function openProfileRotation(serials){
  section.value='devices'
  const serial=serials?.[0]
  if(serial)rotationSettings.value?.open(serial)
}
function inspectAccountMatch(row){
  taskModal.value?.close()
  accountMatching.value?.inspect(row)
}
function copyFromQueue(row){
  taskModal.value?.close()
  if(row.script==='install'&&row.config?.apk_install){deviceApplications.value?.open([row.serial],row);return}
  if(row.script==='test'){deviceDiagnostic.value?.open([row.serial],row);return}
  if(row.script==='scrape_users'){scrapeUsers.value?.open([row.serial],row);return}
  if(row.script==='login'){accountLogin.value?.open([row.serial],row);return}
  if(['view','like','favorite','comment','repost'].includes(row.script)){postActions.value?.open([row.serial],row);return}
  if(['super_marketing','superMarketing'].includes(row.script)){superMarketing.value?.open([row.serial],row);return}
  if(['unfollow_all','unFollowAll'].includes(row.script)){unfollowAll.value?.open([row.serial],row);return}
  if(['follow','unfollow'].includes(row.script)){profileActions.value?.open([row.serial],row);return}
  if(row.script==='follow_back'){followBack.value?.open([row.serial],row);return}
  if(row.script==='switch_account'){accountSwitch.value?.open([row.serial],row);return}
  if(row.script==='match_accounts'){accountMatching.value?.open([row.serial],row.platform,row);return}
  if(row.script==='message' && threadsAvailable && row.platform==='threads'){openThreadsMessages([row.serial],row);return}
  if(row.script==='boost_comment' && scriptPlatforms.value.includes(row.platform)){
    openBoostComments(row.platform,[row.serial],row)
    return
  }
  if(row.script==='delete_reel' && instagramAvailable){deleteReels.value?.open([row.serial],row);return}
  if(row.script==='accountWarmup')row={...row,script:'account_warmup'}
  if(row.script==='custom_script'){customScripts.value?.openCopy(row);return}
  duplicate.value={...row}
  if(row.script==='post'){section.value='feed-post';return}
  if(row.script==='account_warmup'){showWarmup();return}
  if (row.script === 'profile' && ((row.platform === 'threads' && threadsAvailable) || (row.platform === 'instagram' && instagramAvailable))) {
    editAccountProfile(row.platform, [row.serial], row)
    return
  }
  otherCopy.value.open(row)
}
import ActivityLog from './ActivityLog.vue'
import AutoReply from './AutoReply.vue'
import DataDashboard from './DataDashboard.vue'
import StatisticsSummary from './StatisticsSummary.vue'
import ScheduleTemplates from './ScheduleTemplates.vue'
const legacyPlan=ref(null)
function editSchedule(origin,plan){legacyPlan.value={origin,plan}; if(origin==='post')section.value='feed-post';else showWarmup()}
import FeedPost from './FeedPost.vue'
import Accounts from './Accounts.vue'
import AccountMatching from './AccountMatching.vue'
import AccountSwitch from './AccountSwitch.vue'
import PostActions from './PostActions.vue'
import ScrapeUsers from './ScrapeUsers.vue'
const scrapeUsers=ref(null)
const accountMatching=ref(null)
const accountSwitch=ref(null)
const accountLogin=ref(null)
const followBack=ref(null)
const profileActions=ref(null)
const unfollowAll=ref(null)
const postActions=ref(null)
import Materials from './Materials.vue'
import GalleryUpload from './GalleryUpload.vue'
import GroupMaterials from './GroupMaterials.vue'
const materialGroup = ref(0)
function openMaterials(group=0) {materialGroup.value=group;section.value='materials'}

const section = ref('devices')
const scrollPositions=new Map()
watch(section,async (view,previous)=>{
  scrollPositions.set(previous,window.scrollY)
  await nextTick()
  window.scrollTo(0,scrollPositions.get(view) || 0)
  if(view==='devices')refreshOverview().catch(console.error)
  emitEvent('viewChanged',view)
})
const warmupOpened = ref(false)
function showWarmup(){warmupOpened.value=true;section.value='warmup'}

const defaults = {
  screenResolutionSmall: 360,
  screenResolutionBig: 1080,
  screenFpsSmall: 15,
  screenFpsBig: 30,
}
const options = {
  screenResolutionSmall: [240, 360, 480, 720],
  screenResolutionBig: [360, 480, 720, 1080],
  screenFpsSmall: [5, 10, 15, 20, 30],
  screenFpsBig: [15, 24, 30, 60],
}
const settings = reactive({ ...defaults })
for (const key of Object.keys(defaults)) {
  const stored = Number(localStorage.getItem(key))
  if (options[key].includes(stored)) settings[key] = stored
}
function saveSettings(values) {
  for (const key of Object.keys(values)) {
    settings[key] = values[key]
    localStorage.setItem(key, String(values[key]))
  }
}
const preparing = new Map()
function prepare(phone) {
  const request = invoke('prepare_keyboard', { serial: phone.serial })
  preparing.set(phone.real_serial, request)
  delete keyboardErrors[phone.real_serial]
  request.catch((e) => {
    if (preparing.get(phone.real_serial) === request)
      keyboardErrors[phone.real_serial] = String(e)
  })
}
const keyboardErrors = reactive({})
const phones = ref([]),
  selected = ref(null),
  opened = ref(null),
  error = ref(''),
  loading = ref(true)
const dialog = ref(null),
  input = ref(''),
  inputError = ref(''),
  sending = ref(false),
  screen = ref(null)
const active = computed(() =>
  phones.value.find((p) => p.real_serial === opened.value),
)
let unsubscribe, unsubscribeFeed, timer
let refreshQueue = null
let pendingSnapshot
const missingSince = new Map()
let removalTimer
// Resolve ADB addresses before grouping them into physical phones.
function chooseDevices(rows, now) {
  clearTimeout(removalTimer)
  const addresses = new Map(rows.filter(phone => phone.state === 'device')
    .map(phone => [phone.serial, phone]))
  const previous = new Set(phones.value.filter(p => p.state === 'device').map(p => p.serial))
  let nextCheck = Infinity
  for (const phone of phones.value) {
    const serial = phone.serial
    const current = addresses.get(serial)
    if (phone.state !== 'device' || (current?.state === 'device' && !current.real_serial.startsWith('pending_auth_'))) {
      missingSince.delete(serial)
      continue
    }
    const since = missingSince.get(serial) ?? now
    const remaining = 3000 - (now - since)
    if (remaining <= 0) {
      missingSince.delete(serial)
      continue
    }
    missingSince.set(serial, since)
    addresses.set(serial, phone)
    nextCheck = Math.min(nextCheck, remaining)
  }
  if (Number.isFinite(nextCheck))
    removalTimer = setTimeout(refresh, Math.max(0, now + nextCheck - performance.now()) + 1)

  const winners = new Map()
  const transportId = p => /^\d+$/.test(p.transport_id) ? BigInt(p.transport_id) : 0n
  const compare = (a, b) => {
    if (a.state !== b.state && (a.state === 'device' || b.state === 'device'))
      return a.state === 'device' ? 1 : -1
    if (previous.has(a.serial) !== previous.has(b.serial)) return previous.has(a.serial) ? 1 : -1
    if (a.serial.includes(':') !== b.serial.includes(':')) return a.serial.includes(':') ? -1 : 1
    const idA = transportId(a), idB = transportId(b)
    if (idA !== idB) return idA > idB ? 1 : -1
    const bytes = new TextEncoder()
    const left = bytes.encode(a.serial), right = bytes.encode(b.serial)
    for (let i = 0; i < Math.min(left.length, right.length); i++)
      if (left[i] !== right[i]) return left[i] - right[i]
    return left.length - right.length
  }
  for (const phone of addresses.values()) {
    const other = winners.get(phone.real_serial)
    if (!other || compare(phone, other) > 0) winners.set(phone.real_serial, phone)
  }
  return [...winners.values()].map(p=>({...p,sort:p.sort??(Number(localStorage.getItem('sort_'+p.real_serial))||0),group_id:p.group_id??deviceGroups.value[p.real_serial]??deviceGroups.value[p.serial]??0}))
    .sort((a,b)=>a.sort-b.sort||a.group_id-b.group_id||a.serial.localeCompare(b.serial)).map((p,i)=>({...p,key:i+1}))
}
function refresh(event) {
  const snapshot = typeof event?.payload === 'string' ? event.payload : null
  if (refreshQueue) {
    if (snapshot !== null) pendingSnapshot = snapshot
    return refreshQueue
  }
  refreshQueue = (async () => {
    let current = snapshot
    do {
      pendingSnapshot = undefined
      await applySnapshot(current)
      current = pendingSnapshot
    } while (current !== undefined)
    refreshQueue = null
  })()
  return refreshQueue
}
async function applySnapshot(snapshot) {
  try {
    const startedAt = performance.now()
    const rows = await invoke('devices', { snapshot })
    deviceGroups.value=await invoke('warmup_primary_groups').catch(()=>({})) || {}
    const result = chooseDevices(rows, startedAt)
    phones.value = result
    const online = new Set(
      result.filter((p) => p.state === 'device').map((p) => p.real_serial),
    )
    for (const id of preparing.keys())
      if (!online.has(id)) {
        preparing.delete(id)
        delete keyboardErrors[id]
      }
    for (const phone of result)
      if (online.has(phone.real_serial) && !preparing.has(phone.real_serial))
        prepare(phone)
    if (
      !result.some(
        (p) => p.real_serial === opened.value && p.state === 'device',
      )
    )
      closeScreen()
    error.value = ''
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}
function openScreen(phone) {
  if (phone?.state === 'device') {
    selected.value = opened.value = phone.real_serial
  }
}
function closeScreen() {
  dialog.value?.close()
  opened.value = null
  if(selectionBeforeTaskDevice){profileSelection.value=selectionBeforeTaskDevice;selectionBeforeTaskDevice=null}
}
function openInput() {
  inputError.value = ''
  dialog.value.showModal()
}
async function typeText() {
  if (!active.value || sending.value) return
  inputError.value = ''
  sending.value = true
  try {
    await preparing.get(active.value.real_serial)?.catch(() => {})
    await screen.value.replaceText(input.value)
    dialog.value.close()
    screen.value.focus()
    input.value = ''
  } catch (e) {
    inputError.value = String(e)
  } finally {
    sending.value = false
  }
}
const feedApprovals = ref([])
const approvalDialog=ref(null)
const deciding=ref(false)
const firstApproval=computed(()=>feedApprovals.value[0])
watch(firstApproval,async(plan)=>{
  await nextTick()
  if (plan && !approvalDialog.value?.open) approvalDialog.value?.showModal()
  if (!plan && approvalDialog.value?.open) approvalDialog.value.close()
})
async function refreshFeedApprovals() {
  feedApprovals.value = await invoke('pending_feed_approvals') || []
}
async function decideFeed(id, accept) {
  if (deciding.value) return
  deciding.value = true
  try {
    await invoke('decide_feed_approval', {id, accept})
  } catch (e) {
    error.value = String(e)
  } finally {
    try {
      await refreshFeedApprovals()
    } catch (e) {
      error.value = String(e)
    }
    deciding.value = false
  }
}
onMounted(async () => {
  try { ocrEnabled.value=(await invoke('load_launch_options'))?.ocr_fallback_enabled===true } catch(e){error.value=String(e)}
  unsubscribe = await listen('devices-changed', refresh)
  await refresh()
  unsubscribeFeed = await listen('feed-approval-changed', refreshFeedApprovals)
  await refreshFeedApprovals()
  timer = setInterval(refresh, 8000)
})
onBeforeUnmount(() => {
  unsubscribe?.()
  unsubscribeFeed?.()
  clearInterval(timer)
  clearTimeout(removalTimer)
})
</script>
<template>
  <main>
    <p v-if="deviceNotice" role="status">{{deviceNotice}}</p>
    <header>
      <span class="brand">Matrih<span>+</span></span
      ><span class="divider"></span>
      <nav aria-label="Main navigation">
        <button :aria-current="section === 'devices' ? 'page' : undefined" @click="section = 'devices'">Devices</button>
        <button :aria-current="section === 'materials' ? 'page' : undefined" @click="openMaterials()">Materials</button>
        <button :aria-current="section === 'accounts' ? 'page' : undefined" @click="section = 'accounts'">Accounts</button>
        <button :aria-current="section==='tasks'?'page':undefined" @click="openTasks()">Tasks <span v-if="taskCounts[1]+taskCounts[2]">{{taskCounts[1]+taskCounts[2]>99?'99+':taskCounts[1]+taskCounts[2]}}</span></button>
        <button :aria-current="section==='statistics'?'page':undefined" @click="section='statistics'">Statistics</button>
        <button :aria-current="section==='activity'?'page':undefined" @click="section='activity'">Activity log</button>
        <button :aria-current="section==='templates'?'page':undefined" @click="section='templates'">Schedule templates</button>
        <button :aria-current="section==='auto-reply'?'page':undefined" @click="section='auto-reply'">Auto-replies</button>
        <button :aria-current="section==='scripts'?'page':undefined" @click="section='scripts'">Scripts</button>
        <button v-if="section==='feed-post'" aria-current="page">Publish</button>
        <button v-if="section==='warmup'" aria-current="page">Account warm-up</button>
      </nav>
    </header>
    <dialog v-if="firstApproval" ref="approvalDialog" aria-labelledby="feed-approval-title" @cancel.prevent>
      <template v-if="firstApproval">
        <h2 id="feed-approval-title">{{firstApproval.task_action ? (firstApproval.task_action==='stop'?'Stop':'Retry')+' task #'+firstApproval.task_id+'?' : ['follow','unfollow'].includes(firstApproval.script_name)?(firstApproval.script_name==='follow'?'Allow me to subscribe to the list?':'Allow me to unfollow from the list?'):firstApproval.script_name==='login'?'Allow access to saved accounts?':firstApproval.script_name==='message'?'Allow private messages to be sent to Threads?':firstApproval.script_name==='register_custom_script'?'Save the user script?':firstApproval.script_name==='external_rpc_session'?'Allow an external session of the device?':firstApproval.script_name==='profile'?'Allow profile filling '+(firstApproval.platform==='threads'?'Threads':'Instagram')+'?':'Allow task creation?'}}</h2>
        <template v-if="!firstApproval.task_action">
        <p>Requests for confirmation {{feedApprovals.length}}. Launch {{firstApproval.start_time || 'when released'}}.</p>
        <p v-for="target in firstApproval.post_action_assignments || firstApproval.profile_action_assignments || firstApproval.message_assignments || firstApproval.targets" :key="[target.url,target.action,target.recipient,target.serial,target.package,target.username].join('/')">
          <template v-if="target.url">{{target.url}} · </template>
          <template v-if="target.recipient">@{{target.recipient}} · </template>
          {{target.serial}} · {{target.package}} · {{target.username || 'Current account'}}
        <template v-if="target.android_user != null"> • Android profile {{target.android_user}}</template>
        <template v-else-if="(firstApproval.login_android_users || firstApproval.message_android_users)?.[target.serial] != null"> • Android profile {{ (firstApproval.login_android_users || firstApproval.message_android_users)[target.serial] }}</template>
        </p>
        <h3 v-if="firstApproval.script_name==='register_custom_script'">Script contents</h3><h3 v-else-if="firstApproval.script_name==='external_rpc_session'">Assignment and duration of session</h3><h3 v-else>Task settings in {{firstApproval.platform === 'threads' ? 'Threads' : 'Instagram'}}</h3>
        <pre>{{JSON.stringify(firstApproval.config,null,2)}}</pre></template>
        <button :disabled="deciding" @click="decideFeed(firstApproval.id,false)">Decline</button>
        <button :disabled="deciding" @click="decideFeed(firstApproval.id,true)">{{firstApproval.script_name==='register_custom_script'?'Save the script':firstApproval.script_name==='external_rpc_session'?'Allow a session':firstApproval.task_action?'Confirm':'Create tasks'}}</button>
      </template>
    </dialog>
    <WorkProfileSettings ref="workProfileSettings" :phones="phones" />
    <RotationSettings ref="rotationSettings" />
    <dialog ref="statsModal" style="width:90vw;max-height:90vh" @close="statsModalOpen=false"><DataDashboard v-if="statsModalOpen" @notice="showNotice"/><button @click="statsModal.close()">Close</button></dialog>
    <dialog ref="taskModal" style="width:95vw;max-height:90vh" @close="taskModalOpen=false"><Tasks v-if="taskModalOpen" active :phones="phones" @notice="showNotice" @duplicate="copyFromQueue" @match-review="inspectAccountMatch" @device="selectTaskDevice"/><button @click="taskModal.close()">Close</button></dialog>
    <Tasks ref="taskPage" v-show="section==='tasks'" :active="section==='tasks'" :phones="phones" :revision="taskCounts[0]" @notice="showNotice" @duplicate="copyFromQueue" @match-review="inspectAccountMatch" @device="selectTaskDevice"/>
    <AccountProfile v-if="threadsAvailable" ref="threadsMessages" threads-messages :phones="phones" @notice="showNotice" @devices="openProfileRotation"/>
    <AccountProfile ref="boostComments" boost-comments :phones="phones" @notice="showNotice" @devices="openProfileRotation"/>
    <AccountProfile ref="accountProfile" :phones="phones" @notice="showNotice" @devices="openProfileRotation"/>
    <DeleteReels ref="deleteReels" :phones="phones" @notice="showNotice" @devices="openProfileRotation"/>
    <AccountSwitch ref="accountLogin" login :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="section='tasks'" @devices="openProfileRotation" />
    <PostActions ref="postActions" :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="section='tasks'" @devices="openProfileRotation" />
    <SuperMarketing ref="superMarketing" :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="section='tasks'" @devices="openProfileRotation" />
    <AccountSwitch ref="unfollowAll" unfollow-all :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="section='tasks'" @devices="openProfileRotation" />
    <AccountSwitch ref="profileActions" profile-actions :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="section='tasks'" @devices="openProfileRotation" />
    <AccountSwitch ref="followBack" follow-back :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="section='tasks'" @devices="openProfileRotation" />
    <AccountSwitch ref="accountSwitch" :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="section='tasks'" @devices="openProfileRotation" />
    <AccountMatching ref="accountMatching" :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="section='tasks'" @devices="openProfileRotation" />
    <DeviceCommands ref="deviceCommands" :phones="phones" />
    <DeviceApplications ref="deviceApplications" :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="openTasks()" />
    <DeviceDiagnostic ref="deviceDiagnostic" :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="openTasks()" />
    <ScrapeUsers ref="scrapeUsers" :phones="phones" :platforms="scriptPlatforms" @notice="showNotice" @tasks="section='tasks'" />
    <TaskCopy ref="otherCopy" :phones="phones" @devices="section='devices'" @accounts="section='accounts'" />
    <KeepAlive><DataDashboard v-if="section==='statistics'" @notice="showNotice"/></KeepAlive>
    <KeepAlive><ActivityLog v-if="section==='activity'" :phones="phones" @device="selectTaskDevice" @notice="showNotice"/></KeepAlive>
    <AutoReply v-if="section==='auto-reply'" :phones="phones" />
    <CustomScripts ref="customScripts" :active="section==='scripts'" :phones="phones" :selection="profileSelection" :platforms="scriptPlatforms" @notice="showNotice" @devices="openProfileRotation" />
    <ScheduleTemplates v-if="section==='templates'" :phones="phones" @legacy="editSchedule"/>
    <FeedPost :initial-plan="legacyPlan?.origin==='post'?legacyPlan.plan:null" @plan-loaded="legacyPlan=null" :initial-task="duplicate?.script==='post'?duplicate:null" @copied="duplicate=null" @tasks="openTasks" @devices="section='devices'" :phones="phones" v-if="section==='feed-post'" />
    <Warmup @scripts="section='scripts'" :initial-plan="legacyPlan?.origin==='account_warmup'?legacyPlan.plan:null" @plan-loaded="legacyPlan=null" @devices="section='devices'" :initial-task="duplicate?.script==='account_warmup'?duplicate:null" @copied="duplicate=null" @tasks="openTasks" v-if="warmupOpened" v-show="section==='warmup'" :phones="phones" />
    <Materials v-if="section === 'materials'" :key="materialGroup" :initial-group="materialGroup" />
    <Accounts v-else-if="section === 'accounts'" :phones="phones" @device="p=>{section='devices';openScreen(p)}" />
    <template v-else-if="section==='devices'">
    <section class="toolbar">
      <div>
        <button v-if="active" class="back" @click="closeScreen">‹ Devices</button>
        <h1>{{ active ? active.model : 'Devices' }}</h1>
        <p v-if="active" class="serial">{{ active.serial }}</p>
      </div>
      <div class="toolbar-actions">
        <DisplaySettings :settings="settings" @save="saveSettings" />
        <button v-if="active" @click="openInput">Enter text</button>
        <button v-else @click="refresh">Refresh</button>
      </div>
    </section>
    <section v-if="!active && !phones.length" class="empty device-empty">
      <h2>{{ loading ? 'Looking for devices…' : 'No phones connected' }}</h2>
      <p v-if="!loading">
        Connect a phone over USB, enable USB debugging, and approve this Mac on the phone.
      </p>
    </section>
    <details class="device-task-settings" v-if="!active" @toggle="$event.target.open && loadQueueOptions()"><summary>Task settings</summary>
      <label><input type="checkbox" v-model="queueOptions.auto_retry" @change="saveQueueOptions"> Automatically retry failed tasks</label>
      <label><input type="checkbox" v-model="queueOptions.auto_pause_blocked" @change="saveQueueOptions"> Suspend blocked accounts</label>
      <label>Maximum attempts <input type="number" min="1" max="10" v-model.number="queueOptions.max_retry_count" @change="saveQueueOptions"></label>
      <label><input type="checkbox" v-model="queueOptions.random_order" @change="saveQueueOptions"> Random order</label>
      <label><input type="checkbox" v-model="ocrEnabled" @change="saveOcr"> Local text recognition (OCR)</label>
    </details>
    <div class="device-action-groups">
      <section class="device-action-group" aria-label="Accounts">
        <h2>Accounts</h2>
        <div class="toolbar-actions">
          <button @click="accountMatching.open(profileSelection)">Match accounts</button>
          <button @click="accountLogin.open(active?[active.serial]:profileSelection)">Sign in</button>
          <button @click="accountSwitch.open(active?[active.serial]:profileSelection)">Switch account</button>
          <button v-if="instagramAvailable" @click="editAccountProfile('instagram', profileSelection)">Edit Instagram profile</button>
          <button v-if="threadsAvailable" @click="editAccountProfile('threads', profileSelection)">Edit Threads profile</button>
        </div>
      </section>
      <section class="device-action-group" aria-label="Content">
        <h2>Content</h2>
        <div class="toolbar-actions">
          <button @click="section='feed-post'">Publish</button>
          <button @click="postActions.open(active?[active.serial]:profileSelection)">Post actions</button>
          <button v-if="instagramAvailable" @click="deleteReels.open(profileSelection)">Delete Reels</button>
          <GroupMaterials v-if="!active" @open="openMaterials" />
          <GalleryUpload :phones="phones" :active="active" :selected="selected" />
        </div>
      </section>
      <section class="device-action-group" aria-label="Audience">
        <h2>Audience</h2>
        <div class="toolbar-actions">
          <button @click="superMarketing.open(active?[active.serial]:profileSelection)">Campaigns</button>
          <button @click="showWarmup">Account warm-up</button>
          <button @click="scrapeUsers.open(profileSelection)">Collect users</button>
          <button @click="profileActions.open(active?[active.serial]:profileSelection)">Follow or unfollow from a list</button>
          <button @click="followBack.open(active?[active.serial]:profileSelection)">Follow back</button>
          <button @click="unfollowAll.open(active?[active.serial]:profileSelection)">Unfollow everyone</button>
          <button v-if="instagramAvailable" @click="openBoostComments('instagram', profileSelection)">Instagram comment actions</button>
          <button v-if="threadsAvailable" @click="openBoostComments('threads', profileSelection)">Threads comment actions</button>
          <button v-if="threadsAvailable" @click="openThreadsMessages(profileSelection)">Threads direct messages</button>
        </div>
      </section>
      <section class="device-action-group" aria-label="Device tools">
        <h2>Device tools</h2>
        <div class="toolbar-actions">
          <button @click="deviceCommands.open(active?[active.real_serial||active.serial]:profileSelection)">Quick commands</button>
          <button @click="deviceApplications.open(active?[active.real_serial||active.serial]:profileSelection)">Apps</button>
          <button @click="deviceDiagnostic.open(active?[active.real_serial||active.serial]:profileSelection)">Diagnostics</button>
          <button v-if="phones.length>1" :disabled="!selectedProfilePhones.length" @click="workProfileSettings.open(selectedProfilePhones)">Work profiles</button>
          <PhoneTools v-if="active" :key="active.serial" :serial="active.serial" />
          <details class="toolbar-script-menu">
          <summary>Custom scripts</summary>
          <div class="toolbar-script-actions">
            <button v-for="script in customScripts?.scripts" :key="script.id" :disabled="!script.enabled"
              @click="runDeviceScript(script.id,$event)">{{ script.name }}</button>
            <button @click="section='scripts'">Manage scripts</button>
          </div>
        </details>
        </div>
      </section>
    </div>
    <section v-if="!active" class="task-overview"><h2>Task queue</h2>
      <div class="toolbar-actions task-overview-controls">
      <select aria-label="Queue platform" v-model="overviewPlatform"><option value="">All platforms</option><option value="instagram">Instagram</option><option value="threads">Threads</option></select>
        <button @click="openTasks(1)">Running · {{taskCounts[2]}}</button>
        <button v-if="overview.failed_by_script.length" @click="openTasks(3)">Failed · {{taskCounts[3]}}</button>
        <button :disabled="!selectedProfilePhones.some(p=>workerSerials.includes(p.serial)||workerSerials.includes(p.real_serial))" @click="stopSelected(selectedProfilePhones.map(p=>p.real_serial||p.serial))">Stop selected</button>
      </div>
      <div class="task-metrics"><span v-for="(label,i) in ['Queued','Running','Succeeded','Failed']" :key="label">{{label}} · {{overview.counts[i]}}</span></div>
      <button :disabled="retryingOverview" @click="retryOverview">Retry failed tasks · {{overview.retryable_failed || 0}}</button>
      <div v-for="job in runningJobs" :key="job.serial">{{overviewDeviceLabel(job.serial)}} · {{scriptLabel(job.script)}} · {{runningDuration(job.start)}} <button @click="stopSelected([job.serial])">Stop</button></div>
      <div v-if="overview.failed_by_script.length"><strong>Common failures today</strong> <button v-for="g in overview.failed_by_script" :key="g.script_name" @click="openTasks(3)">{{scriptLabel(g.script_name)}} · {{g.count}}</button></div>

    </section>
    <StatisticsSummary v-if="!active" :daily="overviewDaily" :now="overviewClock" @open="section='statistics'"/>
    <section v-if="!active" class="task-overview"><h2>Schedule today</h2><button @click="section='templates'">View templates</button>
      <p v-if="!overview.schedule_today?.length">Nothing scheduled today</p>
      <div v-for="(s,i) in overview.schedule_today" :key="i">{{s.time}} · {{scriptLabel(s.script)}} · {{s.name}} · {{scheduleLabel(s)}}
        <details v-if="s.issue"><summary>Scheduling details</summary><p v-for="reason in s.issue.split('\n')" :key="reason">{{reason}}</p></details>
      </div>
    </section>
    <aside
      v-for="(reason, id) in keyboardErrors"
      :key="id"
      class="error"
      role="alert"
    >
      {{ id }} · {{ reason }}
      <button @click="prepare(phones.find((p) => p.real_serial === id))">
        Retry keyboard setup
      </button>
    </aside>
    <p v-if="error" role="alert" class="error">{{ error }}</p>
    <section v-if="active" class="viewer">
      <PhoneScreen
        ref="screen"
        @error="error = $event"
        :key="active.real_serial"
        :serial="active.serial"
        :size="settings.screenResolutionBig"
        :fps="settings.screenFpsBig"
        large
      />
    </section>
    <section v-if="phones.length" class="grid" aria-label="Devices">
      <article
        v-for="p in phones"
        :key="p.real_serial"
        v-show="opened !== p.real_serial"
        :class="{ chosen: selected === p.real_serial }"
        @click="selected = p.real_serial"
        @dblclick="openScreen(p)"
      >
        <PhoneScreen
          v-if="p.state === 'device' && p.real_serial !== opened"
          :serial="p.serial"
          :size="settings.screenResolutionSmall"
          :fps="settings.screenFpsSmall"
        />
        <div v-else class="unavailable">
          {{
            p.state === 'unauthorized'
              ? 'Confirm USB debugging on your phone'
              : p.state === 'offline'
                ? 'Phone offline'
                : p.state
          }}
        </div>
        <div class="details">
          <div class="name">
            <strong>{{ p.model }}</strong><small>{{
              p.usb ? 'USB' : p.serial.includes(':') ? 'TCP' : 'ADB'
            }}</small>
          </div>
          <p class="serial">{{ p.serial }}</p>
          <label @click.stop @dblclick.stop>
            <input type="checkbox" v-model="profileSelection" :value="p.real_serial || p.serial"> Select device
          </label>
          <button @click.stop="workProfileSettings.open([p])">Android work profile</button>
          <button @click.stop="rotationSettings.open(p.real_serial || p.serial)">Configure IP rotation</button>
          <button :disabled="p.state !== 'device'" @click.stop="openScreen(p)">
            Open screen
          </button>
        </div>
      </article>
    </section>
    <dialog ref="dialog">
      <form @submit.prevent="typeText">
        <label for="phone-text">Text for the active field</label>
        <textarea id="phone-text" v-model="input" autofocus rows="5"></textarea>
        <p v-if="inputError" role="alert" class="error">{{ inputError }}</p>
        <p>The contents of the field on the phone will be replaced.</p>
        <div>
          <button type="button" @click="dialog.close()">Cancel</button
          ><button :disabled="sending || !input">Enter</button>
        </div>
      </form>
    </dialog>
    </template>
  </main>
</template>
