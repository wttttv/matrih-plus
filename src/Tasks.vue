<script setup>
import {computed, onBeforeUnmount, onMounted, ref, watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {listen} from '@tauri-apps/api/event'
import {targetApp} from './warmupPlatforms'
import {taskScriptLabel,statusLabel} from './taskPresentation'
import TaskLog from './TaskLog.vue'

const props = defineProps({phones:Array,active:Boolean,revision:Number})
const emit = defineEmits(['device','duplicate','notice','match-review'])
const rows=ref([]),total=ref(0),size=ref(20),page=ref(1),input=ref(''),query=ref('')
const status=ref(''),platform=ref(''),limit=ref(3),now=ref(Date.now()),loading=ref(false)
const notice=ref(''),log=ref(null),confirm=ref(null),clearing=ref(false),menu=ref(null)
const pages=computed(()=>Math.max(1,Math.ceil(total.value/size.value)))
const numbers=computed(()=>{
  const n=pages.value,p=page.value
  if(n<=7)return Array.from({length:n},(_,i)=>i+1)
  if(p<4)return [1,2,3,4,5,'…',n]
  if(p>n-3)return [1,'…',n-4,n-3,n-2,n-1,n]
  return [1,'…',p-1,p,p+1,'…',n]
})
let request=0,searchTimer,clock,reloadTimer,noticeTimer
const multiple=targetApp()==='all'
function deviceKey(phone) {return phone.key ?? (props.phones.indexOf(phone)+1)}
function deviceFor(serial) {return props.phones.find(p=>p.serial===serial || p.real_serial===serial)}
function tell(message,duration=2500){emit('notice',message,duration);notice.value=message;clearTimeout(noticeTimer);noticeTimer=setTimeout(()=>notice.value='',duration)}
async function refresh() {
  const seq=++request
  loading.value=true
  const term=query.value, numeric=/^\d+$/.test(term)
  const matches=term ? props.phones.filter(p=>numeric ? String(deviceKey(p))===term : [p.serial,p.real_serial].some(s=>s?.toLowerCase().includes(term.toLowerCase()))) : []
  const serials=[...new Set((numeric?matches.slice(0,1):matches).flatMap(p=>[p.real_serial,p.serial]).filter(Boolean))]
  try {
    const result=await invoke('list_tasks_paged',{status:status.value===''?null:Number(status.value), platform:platform.value||null,search:numeric&&serials.length?null:term||null,deviceSerials:serials.length?serials:null,page:page.value,pageSize:size.value})
    if(seq!==request)return
    rows.value=result.data.map(row=>{const phone=deviceFor(row.serial);return {...row,device:phone&&deviceKey(phone)}})
    total.value=result.total
  }catch(e){if(seq===request)tell(String(e),2000)}
  finally{if(seq===request)loading.value=false}
}
function go(n){const value=parseInt(n);if(Number.isFinite(value))page.value=Math.min(pages.value,Math.max(1,value))}
function reset(){if(page.value===1)refresh();else page.value=1}
watch(input,v=>{clearTimeout(searchTimer);searchTimer=setTimeout(()=>{query.value=v.trim();reset()},300)})
watch([status,platform,size],reset)
watch(page,refresh)
async function openScrapeResult(row){
  try{await invoke('open_scrape_result',{id:row.id})}
  catch(e){tell(String(e),4000)}
}
function changed(){if(props.active){clearTimeout(reloadTimer);reloadTimer=setTimeout(refresh,500)}}
const listeners=[]
onMounted(async()=>{for(const event of ['tasks_changed','reload_tasks'])listeners.push(await listen(event,changed))})
onBeforeUnmount(()=>listeners.forEach(off=>off()))

watch(()=>props.active,async active=>{
  clearInterval(clock)
  if(!active){menu.value=null;return}
  clock=setInterval(()=>{if(rows.value.some(r=>[0,1].includes(Number(r.status))))now.value=Date.now()},1000)
  refresh()
  try{const options=await invoke('warmup_queue_options');if(options.max_retry_count)limit.value=options.max_retry_count}catch(e){console.error(e)}
},{immediate:true})
function selectStatus(value){status.value=String(value)}
defineExpose({selectStatus})
onBeforeUnmount(()=>{request++;clearInterval(clock);[searchTimer,reloadTimer,noticeTimer].forEach(clearTimeout)})
function name(row){return row.script==='custom_script' && row.config?.custom_script_name || taskScriptLabel(row)}
function elapsed(r){
  if(!r.start || Number(r.status)===0)return '—'
  const seconds=Math.floor((Number(r.status) === 1?now.value/1000:r.finished)-r.start)
  if(seconds<0 || !Number.isFinite(seconds))return '—'
  return seconds>=3600?Math.floor(seconds/3600)+'h '+Math.floor(seconds%3600/60)+'m':seconds>=60?Math.floor(seconds/60)+'m '+seconds%60+'s':seconds+'s'
}
function pkg(row){
  if(['com.instagram.android','com.instagram.barcelona'].includes(row.package))return 'Official'
  if(row.package==='com.zhiliaoapp.musically')return 'Official (International)'
  if(row.package==='com.ss.android.ugc.trill')return 'Official (Asia)'
  return row.package?'Clone · '+row.package.split('.').at(-1):row.config?.clone_package_prefix?'Clone':'—'
}
const decision=ref(null), resolving=ref(false), resolution=ref(null)
const followingReview=ref(null), followingDialog=ref(null), decidingFollowing=ref(false)
const hasFollowingReview=row=>row.status===2&&row.config?.scheduled_unfollow_review==='waiting'
async function openFollowingReview(row){
  try{
    followingReview.value={task:row.id,...await invoke('read_scheduled_unfollow',{task:row.id})}
    if(!followingDialog.value.open)followingDialog.value.showModal()
  }catch(error){tell(String(error));await refresh()}
}
async function decideFollowing(accept){
  if(decidingFollowing.value || !followingReview.value)return
  const {task,token}=followingReview.value
  decidingFollowing.value=true
  try{
    const ids=await invoke('approve_scheduled_unfollow',{task,token,accept})
    followingDialog.value.close()
    tell(accept?`Tasks set: ${ids.length}`:'Subscribed')
    await refresh()
  }catch(error){
    if(followingDialog.value?.open)followingDialog.value.close()
    tell(String(error))
    await refresh()
  }
  finally{decidingFollowing.value=false}
}
const isReelDeletion=row=>row.script==='delete_reel'
const isCommentAction=row=>row.script==='boost_comment'
const isDirectMessage=row=>row.script==='message'
const isCampaignReview=row=>row.script==='super_marketing' && row.config?.campaign_review==='open'
const acceptLabel=row=>isCampaignReview(row)?'Save assignment':isDirectMessage(row)?'Confirm delivery':isCommentAction(row)?'Confirm action':isReelDeletion(row)?'Confirm removal':row.draft?'Mark the draft as saved':'Mark as published'
const retryLabel=row=>isCampaignReview(row)?'Cancel the task':isDirectMessage(row)?'Complete without confirmation':isCommentAction(row)?'Complete without confirmation':isReelDeletion(row)?'Complete without confirmation':row.draft?'Save the draft again':'Send again'
function choose(row,retry){
  menu.value=null
  decision.value={row,retry}
  resolution.value.showModal()
}
async function resolve(){
  if(resolving.value || !decision.value)return
  resolving.value=true
  const {row,retry}=decision.value
  try{
    if(isCampaignReview(row)){
      await invoke('resolve_super_marketing_legacy_review',{id:row.id,keep:!retry})
    }else if(isDirectMessage(row)){
      await invoke('resolve_threads_message',{id:row.id,token:row.attempt_token,confirmed:!retry})
    }else if(isCommentAction(row)){
      await invoke('resolve_boost_comment',{id:row.id,token:row.attempt_token,confirmed:!retry})
    }else if(isReelDeletion(row)){
      await invoke('resolve_reel_deletion',{id:row.id,token:row.attempt_token,deleted:!retry})
    }else{
      await invoke('resolve_publication',{id:row.id,token:row.attempt_token,retry})
    }
    resolution.value.close()
    tell(isCampaignReview(row)?(retry?'Task cancelled':'Assignment confirmed and queued'):isDirectMessage(row)?'Decision on communication retained':isCommentAction(row)?'Decision on comment retained':isReelDeletion(row)?'Deletion decision retained':retry?'The task is in line':row.draft?'The draft is marked as preserved':'Noted as published')
    await refresh()
  }catch(error){tell(String(error))}
  finally{resolving.value=false}
}
function verifiesAction(row){return !isCampaignReview(row) && (row.follow_verification_pending || row.post_verification_pending || row.script==='super_marketing' && Number(row.status)===4)}
function canStopBatch(row){return (row.config?.unfollow_all_batch || row.config?.campaign?.campaign_id) && [0,1].includes(Number(row.status))}
function retryLimitReached(row) {
  return !row.login_verification_pending && !verifiesAction(row) && row.retry_count >= limit.value
}
function retryDisabled(row) {
  return row.reel_delete_committed || row.comment_action_committed || row.threads_dm_committed || !!row.config?.campaign_review ||
    (!!row.config?.scheduled_unfollow_scan && Number(row.status)===2) ||
    retryLimitReached(row) || (row.login_verification_pending && Number(row.status)!==3) ||
    (verifiesAction(row) && Number(row.status)!==4) || (['follow_back','follow','unfollow','view','like','favorite','comment','repost','super_marketing'].includes(row.script) && [1,2].includes(Number(row.status)))
}
function retryTaskLabel(row) {
  return verifiesAction(row) ? 'Verify result' : row.login_verification_pending ? 'Verify profile' : 'Retry'
}
async function action(cmd,row){
  menu.value=null
  try {
    if(cmd==='copy'){await invoke('write_clipboard',{text:row.message});tell('Copied');return}
    if(cmd==='duplicate'){emit('duplicate',row);return}
    if(cmd==='log'||cmd==='help'){await log.value.open(row,cmd==='help');return}
    if(cmd==='stop-batch'){
      await invoke('cancel_warmup_task',{id:row.id})
      tell('Series stopped')
      await refresh()
      return
    }
    if(cmd==='retry'&&retryLimitReached(row)){tell('The limit of attempts has been reached: '+limit.value);return}
    const result=await invoke(({retry:'retry_task',remove:'delete_task',all:'retry_all_tasks'})[cmd],row?{id:row.id,serial:row.serial}:{})
    if(cmd==='all')tell(result?'Queued: '+result:rows.value.some(r=>r.status==='3')?'The limit of attempts has been reached':'No error tasks')
    else tell(cmd==='retry'?'Task in line':'Task removed')
    await refresh()
  }catch(e){tell(String(e))}
}
async function clearAll(){
  if(clearing.value)return
  clearing.value=true
  try{await invoke('delete_all_tasks');tell('Line cleared');await refresh()}
  catch(e){tell(String(e),2000)}
  finally{clearing.value=false;confirm.value.close()}
}
function openMenu(e,row){menu.value={row,x:Math.min(e.clientX,window.innerWidth-190),y:Math.max(0,Math.min(e.clientY,window.innerHeight-280))}}
</script>
<template>
<section class="tasks-page" @keydown.esc="menu=null">
  <header><h1>Tasks</h1><div><button :disabled="loading" @click="refresh">Refresh</button> <button @click="action('all')">Retry all failed</button> <button @click="confirm.showModal()">Clear all</button></div></header>
  <div class="filters">
    <input type="search" aria-label="Search tasks" placeholder="Script, device, ID or note" v-model="input" @keydown.esc="input=''">
    <select v-model="status" aria-label="Status"><option value="">All statuses</option><option value="0">Waiting</option><option value="1">Running</option><option value="2">Succeeded</option><option value="3">Failed</option><option value="4">Result unconfirmed</option></select>
    <select v-if="multiple" v-model="platform" aria-label="Platform"><option value="">All platforms</option><option value="instagram">Instagram</option><option value="threads">Threads</option><option value="tiktok">TikTok</option></select>
  </div>

  <p>Total {{total}}</p>
  <div class="table-wrap" :aria-busy="loading"><div v-if="loading" class="loading-overlay" role="status">Loading…</div><table :inert="loading"><thead><tr>
    <th>ID</th><th v-if="multiple">Platform</th><th>Script</th><th>Start time</th><th>Duration</th><th>Status</th><th>Note</th><th>Source</th><th>Attempts</th><th>Account</th><th>Package</th><th>Device</th><th>Actions</th>
  </tr></thead><tbody><tr v-for="r in rows" :key="r.id" @contextmenu.prevent="openMenu($event,r)">
    <td>{{r.id}}</td><td v-if="multiple">{{({instagram:"IG",threads:"TH"})[r.platform] || "TK"}}</td><td>{{name(r)}}</td><td>{{r.start_text}}</td><td>{{elapsed(r)}}</td><td>{{r.status>=0&&r.status<=3?statusLabel(r,now):r.status===4?(isCampaignReview(r)?'Assignment awaits decision':isCommentAction(r)?'Action unconfirmed':isReelDeletion(r)?'Deletion unconfirmed':'Delivery unconfirmed'):''}} <button v-if="Number(r.status) === 3" @click="action('help',r)">Assistance</button></td>
    <td><span class="remark" :title="r.message">{{r.message}}</span><button aria-label="Copy note" @click="action('copy',r)">⧉</button></td><td>{{r.source||'ui'}}</td><td>{{r.retry_count||0}}</td><td>{{r.config?.username||'—'}}</td><td :title="r.package">{{pkg(r)}}</td>
    <td :title="r.serial"><button v-if="r.device" @click="deviceFor(r.serial)&&emit('device',deviceFor(r.serial))">№ {{r.device}}</button><span v-else>offline</span></td>
    <td><button @click="action('log',r)">Log</button> <button v-if="hasFollowingReview(r)" @click="openFollowingReview(r)">Review list</button> <button v-if="canStopBatch(r)" @click="action('stop-batch',r)">Stop batch</button> <button v-if="r.script==='scrape_users' && r.status!==0" @click="openScrapeResult(r)">Download file</button> <button v-if="r.script==='match_accounts' && (r.status===2 || r.status===3)" @click="emit('match-review',r)">Account matching</button><template v-if="r.status===4 && verifiesAction(r)"><button @click="action('retry',r)">Verify result</button></template><template v-else-if="r.status===4"><button @click="choose(r,false)">{{acceptLabel(r)}}</button> <button @click="choose(r,true)">{{retryLabel(r)}}…</button></template><template v-else> <button :disabled="retryDisabled(r)" :title="retryLimitReached(r)?'Limit of attempt: '+limit:''" @click="action('retry',r)">{{retryTaskLabel(r)}}</button> <button :disabled="r.script==='auto_reply'" @click="action('duplicate',r)">Duplicate</button> <button @click="action('remove',r)">Delete</button></template></td>
  </tr></tbody></table></div>
  <p v-if="!loading&&!rows.length" role="status">{{input||status!==''||platform ? 'No tasks match these filters.' : 'No tasks yet. Tasks you run will appear here.'}}</p>
  <footer v-if="total" :inert="loading"><select aria-label="Rows per page" v-model.number="size"><option v-for="n in [...new Set([10,20,30,50,100,size])].sort((a,b)=>a-b)" :key="n">{{n}}</option></select>
    <button :disabled="page<=1" @click="go(1)">«</button><button :disabled="page<=1" @click="go(page-1)">‹</button>
    <template v-for="(n,i) in numbers" :key="i"><button v-if="typeof n==='number'" :aria-current="page===n?'page':undefined" @click="go(n)">{{n}}</button><span v-else>…</span></template>
    <button :disabled="page>=pages" @click="go(page+1)">›</button><button :disabled="page>=pages" @click="go(pages)">»</button>
    <input aria-label="Page number" :value="page" @change="e=>{go(e.target.value);e.target.value=page}" @keydown.enter="$event.target.blur()">
  </footer>
  <template v-if="menu"><div class="dismiss" @click="menu=null" @contextmenu.prevent="menu=null"></div><div role="menu" class="task-menu" :style="{left:menu.x+'px',top:menu.y+'px'}">
    <button @click="action('log',menu.row)">Log</button> <button v-if="canStopBatch(menu.row)" @click="action('stop-batch',menu.row)">Stop batch</button><button v-if="Number(menu.row.status) === 3" @click="action('help',menu.row)">Help with error</button><template v-if="menu.row.status===4 && verifiesAction(menu.row)"><button @click="action('retry',menu.row)">Verify result</button></template><template v-else-if="menu.row.status===4"><button @click="choose(menu.row,false)">{{acceptLabel(menu.row)}}</button> <button @click="choose(menu.row,true)">{{retryLabel(menu.row)}}…</button></template><template v-else><button :disabled="retryDisabled(menu.row)" @click="action('retry',menu.row)">{{retryTaskLabel(menu.row)}}</button><button :disabled="menu.row.script==='auto_reply'" @click="action('duplicate',menu.row)">Duplicate</button><button v-if="menu.row.message" @click="action('copy',menu.row)">Copy note</button><button @click="action('remove',menu.row)">Delete</button></template>
  </div></template>
  <dialog ref="confirm" aria-labelledby="clear-tasks-title" @cancel="clearing && $event.preventDefault()"><h2 id="clear-tasks-title">Clear all tasks?</h2><p>All tasks and their logs, including those hidden by filters, will be removed from the queue.</p><button :disabled="clearing" @click="confirm.close()">Cancel</button> <button :disabled="clearing" @click="clearAll">Confirm</button></dialog>
  <dialog ref="followingDialog" aria-labelledby="following-review-title" @cancel="decidingFollowing && $event.preventDefault()">
    <template v-if="followingReview">
      <h2 id="following-review-title">Confirm the unfollow list</h2>
      <p>@{{followingReview.target.username}} · {{followingReview.target.serial}} · {{followingReview.target.package}} · Android {{followingReview.target.android_user}}</p>
      <p>Profiles on the list: {{followingReview.names.length}}</p>
      <ol style="max-height:40vh;overflow:auto"><li v-for="name in followingReview.names" :key="name">@{{name}}</li></ol>
      <button :disabled="decidingFollowing" @click="decideFollowing(true)">{{decidingFollowing?'Checking the list…':'Confirm unfollow'}}</button>
      <button :disabled="decidingFollowing" @click="decideFollowing(false)">Cancel unfollow</button>
      <button :disabled="decidingFollowing" @click="followingDialog.close()">Close</button>
    </template>
  </dialog>
  <dialog ref="resolution" aria-labelledby="task-resolution-title" @cancel="resolving && $event.preventDefault()">
    <template v-if="decision"><h2 id="task-resolution-title">{{(decision.retry?retryLabel(decision.row):acceptLabel(decision.row))+'?'}}</h2>
    <p v-if="isCampaignReview(decision.row)">Task # {{decision.row.id}}. The old target was already being worked on. {{decision.retry?'The task will be cancelled.':'Confirm the production if you want to process this goal again.'}}</p>
    <p v-else-if="isDirectMessage(decision.row)">Task # {{decision.row.id}}. {{decision.retry?'Close the problem with an uncertain outcome.':'Confirm sending if you find a message in the desired Threads dialog.'}}</p>
    <p v-else-if="isCommentAction(decision.row)">Task # {{decision.row.id}}. {{decision.retry?'Close the problem with an uncertain outcome of the last action.':'Confirm the last action if you have checked it in the application.'}}</p>
    <p v-else-if="isReelDeletion(decision.row)">Task # {{decision.row.id}}. {{decision.retry?'Complete the task and leave the outcome of the last removal uncertain.':'Confirm the result of the last deletion if checked on Instagram.'}}</p>
    <p v-else>Task # {{decision.row.id}}. {{decision.retry?(decision.row.draft?'The application can already have a draft saved. The repeat can create a second one.':'The first post could pass. The repeat can create a second post.'):'The task will be completed. There will be no re-sending.'}}</p>
    <p v-if="decision.retry && decision.row.legacy_delivery">The task is left over from the previous version. The list of issued files is unknown. When repeated, the materials will be selected according to the task settings.</p>
    <button :disabled="resolving" @click="resolution.close()">Back</button>
    <button :disabled="resolving" @click="resolve">{{decision.retry?(isCampaignReview(decision.row)||isReelDeletion(decision.row)||isCommentAction(decision.row)||isDirectMessage(decision.row)?retryLabel(decision.row):'Confirmed repeat'):acceptLabel(decision.row)}}</button></template>
  </dialog>
  <TaskLog ref="log" />
</section>
</template>
<style scoped>
.tasks-page {padding:1rem}.tasks-page header,.filters,.tasks-page footer{display:flex;flex-wrap:wrap;align-items:center;gap:.65rem}.tasks-page header{justify-content:space-between;height:auto;padding:0;background:none;color:inherit}.filters{margin:1rem 0}.filters input{min-width:18rem}.loading-overlay{position:absolute;inset:0;z-index:1;display:grid;place-items:center;background:#fff9}.table-wrap{position:relative;overflow:auto}.tasks-page table{width:100%;border-collapse:collapse}.tasks-page th,.tasks-page td{padding:.5rem;text-align:left;vertical-align:top;border-bottom:1px solid #8884}.remark{display:inline-block;max-width:18rem;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.tasks-page footer{margin-top:1rem}.tasks-page footer input{width:4rem}.dismiss{position:fixed;inset:0;z-index:10}.task-menu{position:fixed;display:grid;z-index:11;padding:.4rem;background:Canvas;color:CanvasText;border:1px solid #888;border-radius:6px}
</style>
