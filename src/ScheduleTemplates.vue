<script setup>
import { ref, computed, onMounted, onBeforeUnmount, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import SlotParameters from './SlotParameters.vue'
const props=defineProps({phones:Array})
const emit=defineEmits(['legacy'])
const rows=ref([]), groups=ref([]), members=ref([]), search=ref(''), page=ref(1), size=ref(20)
const form=ref(null), paramsIndex=ref(null), viewing=ref(null), deleting=ref(null), error=ref(''), busy=ref(false)
const days=['pn','Watt','Sir','Wh','Pt','SB','s']
const names={post:'Publish',account_warmup:'Account warm-up',follow_back:'Follow back',unfollow_all:'Unfollow everyone'}
const unique=a=>[...new Set(a)]
const key=r=>r.origin+':'+r.id
function legacy(plan,origin){
  const entries=origin==='post'?[plan,...plan.slots||[]]:[]
  return {...plan,origin,raw:plan,description:plan.description||'',groups:plan.group_id?[plan.group_id]:[],
    devices:origin==='post'?unique(entries.flatMap(e=>e.context.serials)):plan.devices,
    days:origin==='post'?unique(entries.flatMap(e=>e.days)):plan.days,
    slots:origin==='post'?entries.flatMap(e=>e.times.map(time=>({start_time:time,script_name:origin,script_args:e.launch.profile}))):plan.slots.map(s=>({start_time:s.time,script_name:origin,script_args:s.config}))}
}
const term=ref(''),total=ref(0)
const pages=computed(()=>Math.max(1,Math.ceil(total.value/size.value)))
let generation=0,opening=0,debounce
function unwrap(r){return r.origin==='template'?{...r.plan,origin:r.origin}:legacy(r.plan,r.origin)}
async function load(){
  const current=++generation
  try{
    const data=await invoke('list_schedule_templates_paged',{page:page.value,pageSize:size.value,search:term.value||null})
    if(current!==generation)return
    rows.value=data.data.map(unwrap);total.value=data.total
  }catch(e){if(current===generation)error.value=String(e)}
}
onMounted(async()=>{
  await load()
  try{
    const [groupList,warm]=await Promise.all([invoke('material_groups'),invoke('list_warmup_plans')])
    groups.value=groupList;members.value=warm.filter(r=>r.id< -1)
  }catch(e){error.value=String(e)}
})
watch(search,v=>{clearTimeout(debounce);debounce=setTimeout(()=>{term.value=v.trim();page.value=1},300)})
watch(size,()=>page.value=1)
watch([term,page,size],load)
onBeforeUnmount(()=>{++generation;++opening;clearTimeout(debounce)})
async function detail(r){return unwrap(await invoke('get_schedule_template',{origin:r.origin,id:r.id}))}
async function view(r){const ticket=++opening;try{const row=await detail(r);if(ticket===opening)viewing.value=row}catch(e){error.value=String(e)}}
const devices=computed(()=>{
 const map=new Map()
 for(const p of props.phones||[]) {const id=p.real_serial||p.serial;map.set(id,{id,title:p.key?`#${p.key} · ${id}`:id,group:p.group_id})}
 for(const plan of members.value)for(const id of plan.devices){if(!map.has(id))map.set(id,{id,title:id,group:-1-plan.id})}
 for(const id of [...rows.value.flatMap(r=>r.devices),...form.value?.devices||[]])if(!map.has(id))map.set(id,{id,title:id})
 return [...map.values()]
})
const options=computed(()=>devices.value.filter(p=>!form.value?.groups.length||form.value.groups.includes(p.group)))
function filterGroups(){form.value.devices=form.value.devices.filter(id=>options.value.some(p=>p.id===id))}
async function edit(row){
 const ticket=++opening
 if(row){try{row=await detail(row);if(ticket!==opening)return}catch(e){error.value=String(e);return}}
 error.value='';paramsIndex.value=null
 if(row&&row.origin!=='template'){emit('legacy',row.origin,row.raw);return}
 form.value=row?JSON.parse(JSON.stringify(row)):{id:null,name:'',description:'',enabled:true,days:[1,2,3,4,5],groups:[],devices:[],slots:[]}
}
async function write(work){
 if(busy.value)return
 busy.value=true;error.value=''
 try{await work();await load()}catch(e){error.value=String(e)}finally{busy.value=false}
}
function save(){return write(async()=>{await invoke('save_schedule_template',{template:form.value});form.value=null})}
function change(row,remove){return write(async()=>{await invoke('change_schedule_template',{origin:row.origin,id:row.id,delete:remove});deleting.value=null})}
</script>
<template>
<section class="template-page"><div class="template-head"><h2>Schedule templates</h2><button v-if="!form" @click="edit()">Create a template</button><button v-if="!form" @click="load">Refresh</button></div>
<p v-if="error" role="alert">{{error}}</p>
<SlotParameters v-if="form&&paramsIndex!==null" :slot="form.slots[paramsIndex]" @save="args=>{form.slots[paramsIndex].script_args=args;paramsIndex=null}" @cancel="paramsIndex=null"/>
<form v-else-if="form" @submit.prevent="save">
<h3>{{form.id?'Change the template':'New template'}}</h3>
<label>Title: <input v-model="form.name" required></label><label>Description <textarea v-model="form.description"/></label>
<label><input type="checkbox" v-model="form.enabled"> Enabled</label>
<fieldset><legend>Days of the week</legend><label v-for="(day,i) in days"><input type="checkbox" :value="i+1" v-model="form.days">{{day}}</label></fieldset>
<fieldset v-if="groups.length"><legend>Groups</legend><label v-for="g in groups"><input type="checkbox" v-model="form.groups" :value="g.id" @change="filterGroups">{{g.name}}</label></fieldset>
<fieldset><legend>Devices</legend><button type="button" @click="form.devices=options.map(p=>p.id)">Choose all</button><button type="button" @click="form.devices=[]">Withdraw the choice</button><p v-if="!options.length">There are no known devices in the selected groups.</p>
<label v-for="p in options"><input v-model="form.devices" type="checkbox" :value="p.id">{{p.title}}</label></fieldset>
<h3>Time and scenarios</h3>
<div class="slot-row" v-for="(s,i) in form.slots" :key="i">
<input type="time" v-model="s.start_time" required aria-label="Slot time"><select aria-label="Script" v-model="s.script_name" @change="s.script_args=null"><option v-for="(name,k) in names" :value="k">{{name}}</option></select>
<button type="button" @click="paramsIndex=i">{{s.script_args?'Modify the parameters':'Set up parameters'}}</button><button type="button" @click="form.slots.splice(i,1)">Remove the slot</button></div>
<button type="button" @click="form.slots.push({start_time:'09:00',script_name:'account_warmup',script_args:null})">Add a slot</button>
<footer><button :disabled="busy||!form.name.trim()||!form.devices.length||!form.days.length">Save the template</button><button type="button" @click="form=null">Cancel</button></footer></form>
<template v-else>
<label>Search <input type="search" v-model="search" placeholder="Name, description or number"></label>
<table><thead><tr><th>№</th><th>Template</th><th>Days</th><th>Groups</th><th>Devices</th><th>Slots</th><th>Status</th><th>Actions</th></tr></thead><tbody>
<tr v-for="r in rows" :key="key(r)"><td>{{r.id}}</td><td>{{r.name}}<div>{{r.description||'—'}}</div></td><td>{{r.days.map(d=>days[d-1]).join(', ')}}</td><td>{{r.groups.map(id=>groups.find(g=>g.id===id)?.name||'#'+id).join(', ')||'All groups'}}</td><td>{{r.devices.length}}</td><td><button aria-label="View the slots" @click="view(r)">{{r.slots.length}}</button></td><td><button :disabled="busy" @click="change(r,false)">{{r.enabled?'Enabled':'Off'}}</button></td><td><button @click="edit(r)">Change</button><button @click="deleting=r">Delete</button></td></tr>
</tbody></table><p v-if="!rows.length">{{search?'No pattern found':'No schedule templates yet'}}</p>
<footer><button :disabled="page<=1" @click="page--">Back</button> {{page}} of {{pages}} <button :disabled="page>=pages" @click="page++">Next</button>
<label>Rows per page <select v-model.number="size"><option v-for="n in [10,20,30,50,100]">{{n}}</option></select></label></footer>
<div v-if="viewing" class="template-modal" role="dialog" aria-modal="true"><article><h3>{{viewing.name}}</h3><p v-if="!viewing.slots.length">No slots yet</p><div v-for="(s,index) in viewing.slots" :key="index">
  <p>{{index+1}}. {{s.start_time}} · {{names[s.script_name]}}<template v-if="['follow_back','unfollow_all'].includes(s.script_name)"> · {{s.script_args?.platform==='threads'?'Threads':'Instagram'}}</template></p>
  <p v-if="s.script_name==='follow_back' && s.script_args?.enable_send_message">Message: {{s.script_args.message_content}}<template v-if="s.script_args.insert_emoji"> • with emoji</template></p>
</div><button @click="viewing=null">Close</button></article></div>
<div v-if="deleting" class="template-modal" role="dialog" aria-modal="true"><article><h3>Delete the pattern{{deleting.name}}»?</h3><button :disabled="busy" @click="change(deleting,true)">Remove the template</button><button @click="deleting=null">Cancel</button></article></div>
</template></section>
</template>
<style scoped>
.template-page{padding:20px;overflow-x:auto}.template-head,.slot-row,footer{display:flex;align-items:center;flex-wrap:wrap;gap:12px}.template-head{justify-content:space-between}.template-page fieldset,.slot-row,footer{margin:16px 0}.template-page label{display:inline-flex;align-items:center;gap:6px;margin:5px 12px 5px 0}table{width:100%;border-collapse:collapse;margin:18px 0}th,td{text-align:left;vertical-align:top;padding:8px;border-bottom:1px solid #8885}.template-modal{position:fixed;inset:0;display:grid;place-items:center;background:#0006;z-index:10}.template-modal article{background:Canvas;color:CanvasText;padding:24px;max-height:80vh;overflow:auto;border-radius:12px}button+button{margin-left:4px}
</style>
