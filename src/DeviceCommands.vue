<script setup>
import {computed,ref,watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {taskDeviceLabel} from './taskPresentation'

const props=defineProps({phones:Array})
const dialog=ref(), commands=ref([]), chosen=ref(null), edit=ref(null), serials=ref([])
const busy=ref(false), error=ref(''), preview=ref(null), outcome=ref(null), pending=ref('')
const available=computed(()=>props.phones.filter(phone=>!phone.state||phone.state==='device'))
const physical=phone=>phone.real_serial||phone.serial
const selected=computed(()=>commands.value.find(command=>command.id===chosen.value))
let generation=0, revision=0
watch([chosen,serials],()=>{revision++;preview.value=null;outcome.value=null},{deep:true,flush:'sync'})

function update(rows,id=chosen.value){
  commands.value=Array.isArray(rows)?rows:[]
  chosen.value=commands.value.some(command=>command.id===id)?id:commands.value[0]?.id??null
  preview.value=null
}
async function open(selection=[]){
  const ticket=++generation
  busy.value=true
  edit.value=null
  pending.value=''
  error.value=''
  outcome.value=null
  preview.value=null
  serials.value=[...new Set(available.value.filter(phone=>selection.includes(phone.serial)||selection.includes(physical(phone))).map(phone=>phone.serial))]
  if(!dialog.value.open)dialog.value.showModal()
  try{
    const list=await invoke('list_device_commands')
    if(generation===ticket)update(list)
  }catch(e){if(generation===ticket)error.value=String(e)}
  finally{if(generation===ticket)busy.value=false}
}
async function save(){
  if(busy.value||!edit.value)return
  busy.value=true
  error.value=''
  try{
    const previous=edit.value.id
    const list=await invoke('save_device_command',{...edit.value})
    update(list,previous??list.at(-1)?.id)
    edit.value=null
  }catch(e){error.value=String(e)}
  finally{busy.value=false}
}
async function remove(){
  const action=pending.value
  if(!action||busy.value)return
  busy.value=true
  error.value=''
  try{
    const rows=action==='reset'?await invoke('reset_device_commands'):await invoke('delete_device_command',{id:chosen.value})
    update(rows)
    pending.value=''
  }catch(e){error.value=String(e)}
  finally{busy.value=false}
}
async function run(confirm=false){
  if(busy.value||!chosen.value||!serials.value.length)return
  const ticket=generation, version=revision, args={id:chosen.value,serials:serials.value.slice()}
  busy.value=true
  error.value=''
  try{
    if(confirm&&preview.value?.plan.targets.length){
      const confirmed=preview.value
      preview.value=null
      outcome.value=await invoke('run_device_command',{...args,expected:confirmed.plan,token:confirmed.token})
    }else{
      const result=await invoke('preview_device_command',args)
      if(ticket===generation&&version===revision)preview.value=result
    }
  }catch(e){error.value=String(e)}
  finally{busy.value=false}
}
function close(){
  if(busy.value)return
  generation++
  dialog.value.close()
}
defineExpose({open})
</script>

<template>
  <dialog ref="dialog" aria-labelledby="device-commands-title" @cancel.prevent="close">
    <h2 id="device-commands-title">Fast device commands</h2>
    <fieldset :disabled="busy">
      <label>Team team <select v-model="chosen">
        <option v-for="command in commands" :key="command.id" :value="command.id">{{command.name}}</option>
      </select></label>
      <div class="buttons">
        <button @click="edit={id:null,name:'',args:''};pending=''">New team</button>
        <button :disabled="!selected" @click="edit={...selected};pending=''">Change</button>
        <button :disabled="!selected" @click="pending='delete';edit=null">Delete</button>
        <button @click="pending='reset';edit=null">Reset the list</button>
      </div>
      <template v-if="edit">
        <label>Title: <input v-model="edit.name" maxlength="128"></label>
        <label>ADB lines <textarea v-model="edit.args" :rows="6" placeholder="shell input keyevent 3"/></label>
        <p>One command per line. You can put space arguments in quotation marks. For supported operations, the profile is automatically inserted.</p>
        <button :disabled="!edit.name.trim()||!edit.args.trim()" @click="save">Save</button>
        <button @click="edit=null">Cancel</button>
      </template>
      <template v-else-if="pending">
        <p v-if="pending==='reset'">The reset will replace the command list with a standard set.</p>
        <p v-else>Delete the command{{selected?.name}}»?</p>
        <button @click="remove">Confirm {{pending==='reset'?'discharge':'removal'}}</button>
        <button @click="pending=''">Cancel</button>
      </template>
      <fieldset v-else>
        <legend>Devices</legend>
        <p v-if="!available.length">No devices available.</p>
        <label v-for="phone in available" :key="physical(phone)"><input type="checkbox" v-model="serials" :value="phone.serial"> {{phone.model}} · {{physical(phone)}}</label>
      </fieldset>
    </fieldset>
    <template v-if="preview">
      <pre>{{preview.plan.command.args}}</pre>
      <ul>
        <li v-for="target in preview.plan.targets" :key="target.device.serial">
          {{taskDeviceLabel(phones,target.device.serial)}} · Android {{target.android_user}}
        </li>
      </ul>
      <p v-for="issue in preview.issues.errors" :key="issue">{{issue}}</p>
    </template>
    <div v-if="outcome" role="status">
      <section v-for="device in outcome.results" :key="device.serial">
        <h3>{{taskDeviceLabel(phones,device.serial)}}</h3>
        <ul><li v-for="line in device.lines" :key="line.line">Line {{line.line||'—'}} · {{line.status==='ok'?'Ready':line.status==='skipped'?'Skipped':'Failed'}} · {{line.message}}</li></ul>
      </section>
      <p v-for="issue in outcome.issues.errors" :key="issue">{{issue}}</p>
    </div>
    <p v-if="error" role="alert">{{error}}</p>
    <div class="buttons">
      <button :disabled="busy||!!edit||!!pending||!chosen||!serials.length" @click="run(false)">Preview</button>
      <button :disabled="busy||!!edit||!!pending||!preview?.plan.targets.length" @click="run(true)">Execute the team</button>
      <button :disabled="busy" @click="close">Close</button>
    </div>
  </dialog>
</template>

<style scoped>
dialog{width:min(640px,92vw);max-height:88vh;overflow:auto}
label{display:block;margin:7px 0}
textarea{display:block;width:100%;box-sizing:border-box}
fieldset{margin:10px 0}
pre{white-space:pre-wrap;overflow-wrap:anywhere}
.buttons{display:flex;gap:8px;flex-wrap:wrap}
</style>
