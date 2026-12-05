<script setup>
import {computed, ref, watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {emit as broadcast} from '@tauri-apps/api/event'
import {copyParameters,taskDeviceLabel} from './taskPresentation'

const props=defineProps({phones:Array,platforms:Array})
const emit=defineEmits(['tasks','notice'])
const dialog=ref(), serials=ref([]), options=ref({}), busy=ref(false)
const preview=ref(null), queued=ref(false), error=ref('')
const display={instagram:'Instagram',threads:'Threads'}
const packages={instagram:'com.instagram.android',threads:'com.instagram.barcelona'}
const available=computed(()=>props.phones.filter(phone=>!phone.state||phone.state==='device'))
const physical=phone=>phone.real_serial||phone.serial
let generation=0, revision=0

watch([serials,options],()=>{revision++;preview.value=null},{deep:true,flush:'sync'})

async function open(selection=[],row=null){
  const ticket=++generation
  busy.value=true
  queued.value=false
  error.value=''
  preview.value=null
  if(!dialog.value.open)dialog.value.showModal()
  try{
    const [settings,snapshot]=await Promise.all([invoke('load_launch_options'),row?copyParameters(invoke,row):null])
    if(ticket!==generation)return
    const previous=snapshot?.device_diagnostic?.options||row?.config?.device_diagnostic?.options||{}
    const platform=previous.platform||props.platforms[0]
    const configured=settings?.officialPackagesByPlatform?.[platform]
    options.value={
      mode:previous.mode||'basic',platform,package:previous.package||configured?.[0]||packages[platform],
      close_app:previous.close_app??settings?.close_app??true,
      min_interval:previous.min_interval??settings?.task_interval?.[0]??0,
      max_interval:previous.max_interval??settings?.task_interval?.[1]??0,
    }
    serials.value=[...new Set(available.value.filter(phone=>selection.includes(phone.serial)||selection.includes(physical(phone))).map(phone=>phone.serial))]
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

function packageDefault(){options.value.package=packages[options.value.platform]}
function request(){
  const input={...options.value}
  if(input.mode==='basic'){input.package=null;input.close_app=false}
  else input.package=input.package.trim()
  return {serials:serials.value.slice(),options:input}
}

async function run(start){
  if(busy.value||queued.value||!serials.value.length)return
  const ticket=generation, version=revision
  const previous=preview.value
  busy.value=true
  error.value=''
  try{
    const args=request()
    const result=await invoke('preview_device_diagnostic',args)
    if(ticket!==generation||version!==revision)return
    preview.value=result
    if(!start||!result.targets.length)return
    if((previous && JSON.stringify(previous.targets)!==JSON.stringify(result.targets))||
        (!previous && args.options.mode==='interactive')){
      error.value='Check the assignments shown and click "Run" again.'
      return
    }
    const created=await invoke('create_device_diagnostic',{...args,expected:result.targets})
    if(ticket!==generation)return
    queued.value=created.ids.length>0
    if(queued.value){
      await broadcast('reload_tasks',{})
      emit('notice','Diagnostic tasks have been created: '+created.ids.length)
    }
    if(created.errors.length)error.value=created.errors.join(' · ')
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

function close(){
  if(busy.value)return
  generation++
  dialog.value.close()
}
defineExpose({open})
</script>

<template>
  <dialog ref="dialog" aria-labelledby="diagnostic-title" @cancel.prevent="close">
    <h2 id="diagnostic-title">Diagnostics of devices</h2>
    <fieldset :disabled="busy||queued">
      <label>Regime <select v-model="options.mode">
        <option value="basic">Communications and agent verification</option>
        <option value="interactive">Interactive test of the application</option>
      </select></label>
      <label>Platform <select v-model="options.platform" @change="packageDefault">
        <option v-for="platform in platforms" :key="platform" :value="platform">{{display[platform]}}</option>
      </select></label>
      <fieldset>
        <legend>Devices</legend>
        <p v-if="!available.length">No devices available.</p>
        <label v-for="phone in available" :key="physical(phone)">
          <input type="checkbox" v-model="serials" :value="phone.serial"> {{phone.model}} · {{physical(phone)}}
        </label>
      </fieldset>
      <template v-if="options.mode==='interactive'">
        <label>Application package <input v-model="options.package" required></label>
        <label><input type="checkbox" v-model="options.close_app"> Close the application after the test</label>
        <p>The selected application will open. The check presses the tab {{options.platform==='threads'?'"Major."':'"Search."'}}If the agent confirms it on the screen.</p>
      </template>
      <fieldset>
        <legend>Time between tasks (min)</legend>
        <label>Minimum <input v-model.number="options.min_interval" type="number" min="0" max="1440"></label>
        <label>Maximum <input v-model.number="options.max_interval" type="number" min="0" max="1440"></label>
      </fieldset>
    </fieldset>
    <template v-if="preview">
      <p v-if="!preview.targets.length">No eligible assignments.</p>
      <ul v-else>
        <li v-for="entry in preview.targets" :key="entry.target.serial">
          {{taskDeviceLabel(phones,entry.target.serial)}}
          <template v-if="entry.android_user!==null"> · {{entry.options.package}} · Android {{entry.android_user}}</template>
        </li>
      </ul>
      <p v-for="issue in preview.issues.errors" :key="issue">{{issue}}</p>
    </template>
    <p v-if="error" role="alert">{{error}}</p>
    <div class="buttons">
      <button :disabled="busy||queued||!serials.length" @click="run(false)">Preview</button>
      <button :disabled="busy||queued||!serials.length" @click="run(true)">Run</button>
      <button v-if="queued" @click="close();emit('tasks')">View tasks</button>
      <button :disabled="busy" @click="close">Close</button>
    </div>
  </dialog>
</template>

<style scoped>
dialog{width:min(560px,92vw);max-height:88vh;overflow:auto}
label{display:block;margin:7px 0}
fieldset{margin:10px 0}
.buttons{display:flex;gap:8px;flex-wrap:wrap}
</style>
