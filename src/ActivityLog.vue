<script setup>
import { computed, onActivated, onBeforeUnmount, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { targetApp } from './warmupPlatforms'
import { scriptLabel } from './taskPresentation'
import TaskLog from './TaskLog.vue'

const props=defineProps({phones:{type:Array,default:()=>[]}})
const emit=defineEmits(['device','notice'])
const labels={post:'Publish',open:'Opening',close:'Closure',browse_video:'Viewing',view:'View of publication',like:'Likes',follow:'Follow',unfollow:'Unfollow',follow_back:'Follow back',comment:'Commentary',message:'Personal message',match_accounts:'Match accounts',switch_account:'Switching accounts',login:'Log in to the account',share:'Share',swipe:'swipe',favorite:'Conservation',repost:'Repose'}
const filterTypes=['post','open','close','browse_video','view','like','favorite','repost','follow','comment','message','match_accounts','switch_account','login','share','swipe']
const statuses={draft:'Draft saved',success:'Succeeded',pending:'Request sent',failed:'Failed',uncertain:'Result unknown',unconfirmed:'Repeat permitted'}
const brand=targetApp(),platform=ref(''),action=ref(''),search=ref(''),term=ref('')
const page=ref(1),size=ref(20),total=ref(0),rows=ref([]),loading=ref(false),error=ref('')
const confirm=ref(null),pending=ref(null),removing=ref(false),taskLog=ref(null)
const pages=computed(()=>Math.max(1,Math.ceil(total.value/size.value)))
let timer,version=0,linkVersion=0
function device(serial){return props.phones.find(p=>p.serial===serial||p.real_serial===serial)}
const operations={feed:'Publication in the tape',story:'History',reel:'Reel',reel_schedule:'Planned Reel',threads_post:'Publication by Threads',threads_draft:'Threads draft'}
function operation(r){
 try{return r.action_type==='post'&&operations[JSON.parse(r.action_data)?.operation]}catch{return null}
}
function postView(r){
 if(r.action_type!=='post')return null
 try{
  const d=JSON.parse(r.action_data)
  if(!d||!Array.isArray(d.files)||!d.files.length||!d.files.every(f=>typeof f==='string')||(d.folder!=null&&typeof d.folder!=='string'))return null
  const folder=(d.folder||'').replace(/[\\/]+$/,''), separator=(d.folder||'').includes('\\')?'\\':'/'
  return {label:(d.username?d.username+' · ':'')+d.files.join(', '),paths:d.files.map(f=>folder?folder+separator+f:f).join('\n')}
 }catch{return null}
}
function time(value){
 if(!value)return '—'
 const d=new Date(value)
 if(!Number.isFinite(d.getTime()))return String(value)
 const two=n=>String(n).padStart(2,'0')
 return two(d.getMonth()+1)+'-'+two(d.getDate())+' '+two(d.getHours())+':'+two(d.getMinutes())
}
async function refresh(){
 const request=++version;loading.value=true;error.value=''
 try{
  const result=await invoke('get_activity_log_paged',{platform:platform.value||null,actionType:action.value||null,search:term.value||null,page:page.value,pageSize:size.value})
  if(request!==version)return
  total.value=result.total;rows.value=result.data.map(r=>({...r,post:postView(r)}))
  if(page.value>pages.value)page.value=pages.value
 }catch(e){if(request===version)error.value=String(e)}finally{if(request===version)loading.value=false}
}
watch(search,v=>{clearTimeout(timer);timer=setTimeout(()=>{term.value=v.trim()},300)})
watch([term,platform,action,size],()=>{page.value=1},{flush:'sync'})
watch([term,platform,action,size,page],refresh)
onActivated(refresh)
onBeforeUnmount(()=>{clearTimeout(timer);++version;++linkVersion})
function ask(row){pending.value=row;confirm.value.showModal()}
async function remove(){
 if(removing.value)return
 removing.value=true
 try{
  if(pending.value)await invoke('delete_activity_log',{id:pending.value.id})
  else await invoke('delete_all_activity_log')
  confirm.value.close();await refresh()
 }catch(e){error.value=String(e);confirm.value.close()}finally{removing.value=false}
}
async function copy(text){try{await invoke('write_clipboard',{text});emit('notice','Copied',2000)}catch(e){console.error(e)}}
async function openTask(r){
 const request=++linkVersion
 try{
  const task=await invoke('activity_task',{event:r.id})
  if(request!==linkVersion)return
  if(task&&task.id===r.task_id){await taskLog.value.open({...task,activityEvent:r.id});return}
  await refresh();emit('notice','Task removed',2000)
 }catch(e){error.value=String(e)}
}
</script>
<template><section class="activities"><header><h2>Activity log</h2>
<button @click="refresh">Refresh</button><button @click="ask(null)">Clear the entire journal</button></header>
<div class="filters"><label>Search <input type="search" v-model="search" placeholder="Device, action, data or ID"></label>
<label v-if="brand==='all'">Platform <select v-model="platform"><option value="">All platforms</option><option value="instagram">Instagram</option><option value="threads">Threads</option></select></label>
<label>Action <select v-model="action"><option value="">All actions</option><option v-for="v in filterTypes" :key="v" :value="v">{{labels[v]}}</option></select></label></div>
<p v-if="error" role="alert">{{error}}</p><p v-if="loading">Loading the magazine…</p>
<template v-else-if="!error"><p v-if="!rows.length">{{term||action||platform?'There are no records under these terms':'Journal is empty'}}</p>
<div v-else class="scroll"><table><thead><tr><th>ID</th><th v-if="brand==='all'">Platform</th><th>Device</th><th>Action</th><th>Script</th><th>Status</th><th>Data data</th><th>Note</th><th>Time</th><th></th></tr></thead>
<tbody><tr v-for="r in rows" :key="r.id"><td>{{r.id}}</td><td v-if="brand==='all'">{{r.platform}}</td><td><button v-if="device(r.serial)?.key" :title="r.serial" @click="emit('device',device(r.serial))">{{device(r.serial).key}}</button><span v-else :title="r.serial">offline</span></td>
<td>{{operation(r)||labels[r.action_type]||r.action_type}}</td><td><button v-if="r.task_id!=null" :title="'Open the task journal #'+r.task_id" @click="openTask(r)">{{scriptLabel(r.script_name)}} #{{r.task_id}}</button><span v-else>{{r.script_name?scriptLabel(r.script_name):'—'}}</span></td>
<td>{{statuses[r.status]||r.status||'—'}}</td><td><template v-if="r.action_data"><span :title="r.post?.paths||r.action_data">{{r.post?.label||r.action_data}}</span> <button @click="copy(r.post?.paths||r.action_data)" aria-label="Copy the data">Copy</button></template><span v-else>—</span></td>
<td><template v-if="r.remark">{{r.remark}} <button aria-label="Copy the note" @click="copy(r.remark)">Copy</button></template><span v-else>—</span></td><td>{{time(r.create_time)}}</td><td><button @click="ask(r)">Delete</button></td></tr></tbody></table></div></template>
<footer><button :disabled="page<=1" @click="page--">Back</button><label>Page <input class="page-number" type="number" :min="1" :max="pages" :value="page" @change="page=Math.min(pages,Math.max(1,Math.trunc(Number($event.target.value)||1)));$event.target.value=page"></label> of {{pages}} · Total {{total}}<button :disabled="page>=pages" @click="page++">Next</button>
<label>Rows per page <select v-model.number="size"><option v-for="n in [10,20,30,50,100]" :key="n">{{n}}</option></select></label></footer>
<dialog ref="confirm"><h3>{{pending?'Delete the entry #'+pending.id+'?':'Clear the entire action log?'}}</h3><p v-if="!pending">Records of all platforms, including those hidden by filters, will be deleted.</p><button :disabled="removing" @click="remove">{{pending?'Delete the recording':'Clear all'}}</button> <button autofocus @click="confirm.close()">Cancel</button></dialog>
<TaskLog ref="taskLog"/></section></template>
<style scoped>.page-number{width:5em}.activities{padding:20px}.activities header,.filters,footer{display:flex;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:16px}.activities h2{margin-right:auto}.scroll{overflow:auto}table{border-collapse:collapse;width:100%;font-size:.9em}th,td{text-align:left;vertical-align:top;padding:8px;border-bottom:1px solid #8885}td:nth-last-child(3),td:nth-last-child(4){max-width:24rem;overflow-wrap:anywhere}footer{margin-top:16px}dialog{max-width:28rem}</style>
