<script setup>
import {computed, ref, watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {emit as broadcast} from '@tauri-apps/api/event'
import {copyParameters,taskDeviceLabel} from './taskPresentation'

const props=defineProps({phones:Array,platforms:Array})
const emit=defineEmits(['tasks','notice'])
const dialog=ref(), serials=ref([]), platform=ref(''), action=ref('open'), packageName=ref(''), files=ref([])
const busy=ref(false), plan=ref(null), outcome=ref(null), error=ref('')
const devices=computed(()=>props.phones.filter(phone=>!phone.state||phone.state==='device'))
const labels={open:'Open app',stop:'Stop app',clear:'Clear the data',uninstall:'Delete the appendix',install:'Install APK'}
const confirmations={open:'Confirm discovery',stop:'Confirm stoppage',clear:'Confirm cleanup',uninstall:'Confirm removal',install:'Confirm APK installation'}
const titles={instagram:'Instagram',threads:'Threads'}
const defaults={instagram:'com.instagram.android',threads:'com.instagram.barcelona'}
const physical=phone=>phone.real_serial||phone.serial
const fileName=path=>path.split(/[\\/]/).at(-1)
let generation=0, revision=0
let packageSettings={}

watch([serials,platform,action,packageName,files],()=>{revision++;plan.value=null;outcome.value=null},{deep:true,flush:'sync'})

async function open(selection=[],row=null){
  const ticket=++generation
  busy.value=true
  error.value=''
  plan.value=null
  outcome.value=null
  if(!dialog.value.open)dialog.value.showModal()
  try{
    const [options,snapshot]=await Promise.all([invoke('load_launch_options'),row?copyParameters(invoke,row):null])
    if(ticket!==generation)return
    packageSettings=options?.officialPackagesByPlatform||{}
    platform.value=row?.platform||props.platforms[0]
    action.value=row?'install':'open'
    packageName.value=packageSettings[platform.value]?.[0]||defaults[platform.value]
    const path=snapshot?.apk_install?.file?.path||row?.config?.apk_install?.file?.path
    files.value=path?[path]:[]
    serials.value=[...new Set(devices.value.filter(phone=>selection.includes(phone.serial)||selection.includes(physical(phone))).map(phone=>phone.serial))]
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

async function pick(){
  busy.value=true
  error.value=''
  try{
    const chosen=await invoke('pick_device_apks')
    if(chosen?.length)files.value=chosen
  }catch(e){error.value=String(e)}
  finally{busy.value=false}
}

function request(){
  return {serials:serials.value.slice(),platform:platform.value,action:action.value,
    package:action.value==='install'?null:packageName.value.trim(),files:action.value==='install'?files.value.slice():[]}
}

async function run(confirm){
  if(busy.value||!serials.value.length)return
  const ticket=generation, version=revision, captured=request()
  busy.value=true
  error.value=''
  try{
    if(confirm && plan.value?.plan.targets.length){
      outcome.value=await invoke('run_device_apps',{request:captured,expected:plan.value.plan,token:plan.value.token})
      if(outcome.value.created.ids.length){
        await broadcast('reload_tasks',{})
        emit('notice','Installation tasks are created: '+outcome.value.created.ids.length)
      }
      plan.value=null
    }else{
      const result=await invoke('preview_device_apps',{request:captured})
      if(ticket===generation&&version===revision)plan.value=result
    }
  }catch(e){error.value=String(e);if(confirm)plan.value=null}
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
  <dialog ref="dialog" aria-labelledby="device-apps-title" @cancel.prevent="close">
    <h2 id="device-apps-title">Applications on devices</h2>
    <fieldset :disabled="busy">
      <label>Action <select v-model="action"><option v-for="(label,key) in labels" :key="key" :value="key">{{label}}</option></select></label>
      <label>Platform <select v-model="platform" @change="packageName=packageSettings[platform]?.[0]||defaults[platform]">
        <option v-for="name in platforms" :key="name" :value="name">{{titles[name]}}</option>
      </select></label>
      <fieldset>
        <legend>Devices</legend>
        <p v-if="!devices.length">No devices available.</p>
        <label v-for="phone in devices" :key="physical(phone)"><input type="checkbox" v-model="serials" :value="phone.serial"> {{phone.model}} · {{physical(phone)}}</label>
      </fieldset>
      <template v-if="action==='install'">
        <button @click="pick">Select APK</button>
        <ul v-if="files.length"><li v-for="file in files" :key="file">{{fileName(file)}}</li></ul>
      </template>
      <label v-else>Android Package <input v-model="packageName" list="device-package-options" required>
        <datalist id="device-package-options">
          <option v-for="pkg in [...new Set([defaults[platform],...(packageSettings[platform]||[])])]" :key="pkg" :value="pkg"></option>
        </datalist>
      </label>
    </fieldset>
    <template v-if="plan">
      <p v-if="action==='clear'||action==='uninstall'">{{labels[action]}}. Check the package and Android profiles before confirming.</p>
      <ul v-if="plan.plan.targets.length">
        <li v-for="target in plan.plan.targets" :key="target.device.serial">{{taskDeviceLabel(phones,target.device.serial)}} · Android {{target.android_user}}<template v-if="plan.plan.package"> · {{plan.plan.package}}</template></li>
      </ul>
      <p v-else>No confirmed assignments.</p>
      <ul v-if="plan.plan.files.length"><li v-for="file in plan.plan.files" :key="file.path">{{file.name}}<template v-if="file.package"> · {{file.package}}</template></li></ul>
      <p v-for="issue in plan.issues.errors" :key="issue">{{issue}}</p>
    </template>
    <div v-if="outcome" role="status">
      <p v-for="result in outcome.results" :key="result.serial">{{taskDeviceLabel(phones,result.serial)}} · {{result.status==='ok'?'Ready':'Failed'}} · {{result.message}}</p>
      <p v-for="issue in outcome.created.errors" :key="issue">{{issue}}</p>
    </div>
    <p v-if="error" role="alert">{{error}}</p>
    <div class="buttons">
      <button :disabled="busy||!serials.length" @click="run(false)">Preview</button>
      <button :disabled="busy||!plan?.plan.targets.length" @click="run(true)">{{confirmations[action]}}</button>
      <button v-if="outcome?.created.ids.length" @click="close();emit('tasks')">View tasks</button>
      <button :disabled="busy" @click="close">Close</button>
    </div>
  </dialog>
</template>

<style scoped>
dialog{width:min(580px,92vw);max-height:88vh;overflow:auto}
label{display:block;margin:7px 0}
fieldset{margin:10px 0}
.buttons{display:flex;gap:8px;flex-wrap:wrap}
</style>
