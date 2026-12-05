<script setup>
import {nextTick, onBeforeUnmount, ref} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {emit as emitEvent} from '@tauri-apps/api/event'
import {taskDeviceLabel,hookWait} from './taskPresentation'

const props=defineProps({phones:Array, version:Function})
const emit=defineEmits(['devices','notice'])
const dialog=ref(null), kind=ref(''), missing=ref([])
let resolveChoice
async function ask(name, serials) {
  kind.value=name
  missing.value=serials
  await nextTick()
  dialog.value.showModal()
  return new Promise(resolve=>{resolveChoice=resolve})
}
function choose(action) {
  resolveChoice?.(action)
  resolveChoice=null
  dialog.value?.close()
}
onBeforeUnmount(()=>resolveChoice?.('back'))
async function check(context, options) {
  try {return await reviewWarnings(context, options)}
  catch(error){
    const message=error instanceof Error ? error.message : String(error)
    await emitEvent('NOTIFY',{type:'error',message,timeout:4000})
    emit('notice',message)
    return false
  }
}
async function reviewWarnings(context, options) {
  const version=props.version()
  const checkVersion=()=>{if(version!==props.version())throw Error("The settings changed during the pre-check. Check them out and run them again.")}
  const selected=[...new Set(context.serials.map(id=>props.phones.find(p=>p.serial===id)?.real_serial || id))]
  if (!selected.length) return true
  if (options.rotate_proxy) {
    const ids=await invoke('missing_rotations',{serials:selected})
    if(ids?.length){
      const choice=await ask('devices',ids)
      if(choice==='configure')emit('devices',ids)
      if(choice!=='continue')return false
    }
  }
  if (context.multi) {
    const ids=await invoke('get_devices_without_bound_accounts',{serials:selected,platform:context.platform})
    if(ids?.length){
      const choice=await ask('accounts',ids)
      if(choice==='match'){
        checkVersion()
        const args={enable_multi_account:false, selectedPlatform:context.platform,
          rotate_proxy:!!options.rotate_proxy, close_app:!!options.close_app,
          official_packages:context.packages,clone_package_prefix:(context.prefix||'').trim(),
          min_interval:context.min_interval,max_interval:context.max_interval}
        const hook=Number(options.before_task_custom_script_id)
        if(Number.isInteger(hook) && hook>0){
          args.before_task_custom_script_id=hook
          args.before_task_wait_secs=hookWait(options.before_task_wait_secs)
          args.before_task_continue_on_error=!!options.before_task_continue_on_error
        }
        const serials=[...new Set(ids.map(id=>String(id).trim()).filter(Boolean))]
        let result
        try {result=await invoke('create_match_tasks',{serials,platform:context.platform,options:args})}
        catch(error){result={ids:[],errors:[String(error)],failure_reasons:[String(error)]}}
        const count=result.ids.length
        if(count){
          await emitEvent('reload_tasks',{})
          await emitEvent('NOTIFY',{type:result.errors.length?'warning':'success',message:'Tasks are in place: '+count,timeout:2000})
        }
        const messages=[]
        if(count)messages.push('The tasks of matching accounts are created: '+count+'. Suggestions will be available in Tasks.')
        if(!count || result.errors.length){
          const message='It was not possible to create all the tasks of matching accounts: '+(result.failure_reasons?.filter(Boolean).join('; ') || 'Unknown error')
          messages.push(message)
          await emitEvent('NOTIFY',{type:'error',message,timeout:4000})
        }
        emit('notice',messages.join(' '))

      }
      if(choice!=='continue')return false
    }
  }
  checkVersion()
  return true
}
defineExpose({check})
</script>
<template><dialog ref="dialog" @cancel.prevent="choose('back')">
  <h2>{{kind==='devices'?'No IP change URL specified':'No tied account'}}</h2>
  <p>{{missing.map(id=>taskDeviceLabel(phones,id)).join(', ')}}</p>
  <button @click="choose('back')">Back</button>
  <button v-if="kind==='devices'" @click="choose('configure')">Set up</button>
  <button v-else @click="choose('match')">Link accounts</button>
  <button @click="choose('continue')">Continue</button>
</dialog></template>
