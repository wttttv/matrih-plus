<script setup>
import TaskLaunchWarnings from './TaskLaunchWarnings.vue'
import {hookWait, copyParameters} from './taskPresentation'
import {ref,nextTick,watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
const emit=defineEmits(['devices','accounts'])
const warnings=ref(null)
const props=defineProps({phones:Array})
const multiNames=['post','account_warmup','profile','message','massDM','follow_back','unFollowAll','delete_post','delete_reel','privacy_settings','privacySettings','boostUsers','boostPosts','massComment','boost_live','boost_comment','follow_suggested','superMarketing','ban_analysis','switch_account','test','accountWarmup','followBack','deletePost','deleteReel','boostLives','boostComments','followSuggested','banAnalysis','switchAccount']
const dialog=ref(null),name=ref(''),common=ref({}),serials=ref([]),help=ref(false),status=ref('')
let copyRevision=0
watch([common,serials],()=>{copyRevision++},{deep:true,flush:"sync"})
async function open(row){
  const [snapshot,prefs]=await Promise.all([
    copyParameters(invoke,row),
    invoke('load_launch_options').catch(()=>null)
  ])
  const data=snapshot
  const raw=data && typeof data==='object' && !Array.isArray(data) ? data : row.config || {}
  const base=prefs || {}
  const platform=row.platform || raw.selectedPlatform || base.selectedPlatform || 'instagram'
  const interval='min_interval' in raw || 'max_interval' in raw
    ? [Number(raw.min_interval || 0),Number(raw.max_interval || 0)] : base.task_interval || [0,0]
  const hasHook=Object.hasOwn(raw,'before_task_custom_script_id')
  const packages=Array.isArray(raw.official_packages)?raw.official_packages:base.officialPackagesByPlatform?.[platform] || []
  name.value=row.script
  common.value={platform,packages:packages.join(', '),prefix:raw.clone_package_prefix ?? base.clonePackagePrefixByPlatform?.[platform] ?? '',
    multi:raw.enable_multi_account ?? base.enable_multi_account, rotate:raw.rotate_proxy ?? base.rotate_proxy,close:raw.close_app ?? base.close_app ?? true,
    min:interval[0], max:interval[1],method:raw.switch_account_method ?? base.switch_account_method ?? 'profile',
    hook:hasHook?raw.before_task_custom_script_id:base.before_task_script_id,
    wait:hookWait(hasHook?raw.before_task_wait_secs:base.before_task_wait_secs),
    continueOnError:!!(hasHook?raw.before_task_continue_on_error:base.before_task_continue_on_error)}
  const serial=(row.serial || '').trim()
  const device=props.phones.find(p=>p.real_serial===serial || p.serial===serial)
  serials.value=serial && (!props.phones.length || device)?[device?.real_serial || serial]:[]
  help.value=false;status.value=''
  await nextTick();dialog.value.showModal()
}
async function checkRun(){
  status.value=''
  if(common.value.max<common.value.min){status.value='Check the time between tasks';return}
  if(props.phones.length && serials.value.some(serial=>!props.phones.some(p=>p.real_serial===serial || p.serial===serial))){status.value='Selected device not available';return}
  try {
    const c=common.value
    await warnings.value.check({serials:serials.value,platform:c.platform,multi:c.multi && multiNames.includes(name.value),
      packages:c.packages.split(',').map(p=>p.trim()).filter(Boolean),prefix:c.prefix,min_interval:c.min,max_interval:c.max},
      {rotate_proxy:c.rotate,close_app:c.close,before_task_custom_script_id:c.hook,before_task_wait_secs:c.wait,before_task_continue_on_error:c.continueOnError})
  }catch(e){status.value=String(e)}
}
defineExpose({open})
</script>
<template><dialog ref="dialog"><h2>{{name}}</h2>
  <label>Platform <select v-model="common.platform"><option value="instagram">Instagram</option><option value="threads">Threads</option></select></label>
  <fieldset><legend>Devices</legend><label v-for="p in phones" :key="p.serial"><input type="checkbox" v-model="serials" :value="p.real_serial">{{p.model}} · {{p.serial}}</label></fieldset>
  <p role="alert">The chosen platform does not support this script.</p>
  <label>Packages <input v-model="common.packages"></label><label>Clone prefix <input v-model="common.prefix"></label>
  <label v-if="multiNames.includes(name)"><input type="checkbox" v-model="common.multi"> Multiple accounts</label>
  <label v-if="multiNames.includes(name) && common.multi">Switching accounts <select v-model="common.method"><option value="profile">Through profile</option><option value="settings">Through settings</option></select></label>
  <label><input type="checkbox" v-model="common.rotate"> Changing IP before the task</label><label><input type="checkbox" v-model="common.close"> Close app when the task ends</label>
  <label>Pre-launch script <input v-model="common.hook"></label><label>Wait (s) <input type="number" min="0" v-model.number="common.wait"></label>
  <label><input type="checkbox" v-model="common.continueOnError"> Continue if the preliminary scenario is wrong</label>
  <fieldset v-if="name!=='superMarketing'"><legend>Time between tasks (min)</legend><input aria-label="Minimum" type="number" min="0" v-model.number="common.min"><input aria-label="Maximum" type="number" min="0" v-model.number="common.max"></fieldset>
  <details><summary>Reference</summary>Select the device and start parameters.</details>
  <p v-if="status" role="alert">{{status}}</p><button :disabled="!serials.length" @click="checkRun()">Run</button> <button @click="dialog.close()">Cancel</button>
</dialog><TaskLaunchWarnings :version="()=>copyRevision" ref="warnings" :phones="phones" @devices="dialog.close();emit('devices')" @notice="status=$event" /></template>
<style scoped>dialog{max-height:80vh;overflow:auto}label{display:block;margin:.5rem 0}</style>
