<script setup>
import {computed, nextTick, ref, watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {emit as broadcast} from '@tauri-apps/api/event'
import {copyParameters, hookWait, taskDeviceLabel} from './taskPresentation'
import TaskLaunchWarnings from './TaskLaunchWarnings.vue'

const props=defineProps({phones:Array,platforms:Array})
const emit=defineEmits(['notice','tasks','devices'])
const dialog=ref(), warnings=ref(), mode=ref('setup'), form=ref({}), scripts=ref([])
const serials=ref([]), targetPreview=ref(null), result=ref(null), task=ref(null)
const selected=ref([]), busy=ref(false), error=ref(''), queued=ref(false)
let revision=0, generation=0

const platformNames={instagram:'Instagram',threads:'Threads'}
const actions={bind:'Link',import:'Add and link',signed_out:'Mark signed out',conflict:'A few records with that name',paused:'Account suspended'}
const applicable=row=>['bind','import','signed_out'].includes(row.action)
const canConfirm=computed(()=>result.value?.phase==='ready' && selected.value.length>0 && !busy.value)
const available=computed(()=>props.phones.filter(phone=>phone.state==='device' || !phone.state))
const physical=phone=>phone.real_serial || phone.serial

watch([form,serials],()=>{
  revision++
  targetPreview.value=null
},{flush:'sync',deep:true})

function show(kind) {
  mode.value=kind
  busy.value=true
  error.value=''
  queued.value=false
  const ticket=++generation
  if (!dialog.value.open) dialog.value.showModal()
  return ticket
}

async function open(selection=[], platform=props.platforms[0], taskRow=null) {
  const ticket=show('setup')
  targetPreview.value=null
  try {
    const [settings, snapshot, list]=await Promise.all([
      invoke('load_launch_options'),
      taskRow ? copyParameters(invoke,taskRow) : null,
      invoke('list_warmup_scripts').catch(()=>[]),
    ])
    if(ticket!==generation)return
    const params={...taskRow?.config,...snapshot}
    const p=taskRow?.platform || platform || props.platforms[0]
    const stored=taskRow && typeof params.package==='string' && params.package
    const packages=stored ? [params.package] : params.official_packages ?? settings?.officialPackagesByPlatform?.[p] ?? []
    form.value={
      platform:p, packages:packages.join(', '),
      prefix:stored ? '' : params.clone_package_prefix ?? settings?.clonePackagePrefixByPlatform?.[p] ?? '',
      rotate:params.rotate_proxy ?? settings?.rotate_proxy ?? false,close:params.close_app ?? settings?.close_app ?? true,
      min:params.min_interval ?? settings?.task_interval?.[0] ?? 0,
      max:params.max_interval ?? settings?.task_interval?.[1] ?? 0,
      hook:params.before_task_custom_script_id ?? settings?.before_task_script_id ?? '',
      wait:params.before_task_wait_secs ?? settings?.before_task_wait_secs ?? 0,
      continueOnError:params.before_task_continue_on_error ?? settings?.before_task_continue_on_error ?? false,
      packageSettings:settings?.officialPackagesByPlatform || {},prefixSettings:settings?.clonePackagePrefixByPlatform || {},
    }
    scripts.value=list
    serials.value=[...new Set(available.value.filter(phone=>selection.includes(phone.serial) || selection.includes(physical(phone))).map(physical))]
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

function platformChanged() {
  form.value.packages=(form.value.packageSettings[form.value.platform]||[]).join(', ')
  form.value.prefix=form.value.prefixSettings[form.value.platform]||''
}

function request() {
  const values=form.value
  return {serials:[...serials.value],platform:values.platform,options:{
    rotate_proxy:!!values.rotate, close_app:!!values.close,
    official_packages:values.packages.split(',').map(packageName=>packageName.trim()).filter(Boolean),
    clone_package_prefix:values.prefix.trim(),
    min_interval:Number(values.min)||0,max_interval:Number(values.max)||0,
    before_task_custom_script_id:Number(values.hook)||null, before_task_wait_secs:hookWait(values.wait),
    before_task_continue_on_error:!!values.continueOnError,
  }}
}

async function plan(start) {
  if(busy.value || !serials.value.length || !form.value.platform)return
  if(Number(form.value.min)<0 || Number(form.value.max)<Number(form.value.min)){
    error.value='Check the time between tasks'
    return
  }
  const version=revision, ticket=generation, captured=request()
  busy.value=true
  error.value=''
  try{
    const context={
      serials:captured.serials,platform:captured.platform,multi:false,
      packages:captured.options.official_packages,prefix:captured.options.clone_package_prefix,
    }
    if(start && !await warnings.value.check(context,captured.options))return
    if(version!==revision || ticket!==generation)return
    const latest=await invoke('preview_match_tasks',captured)
    if(version!==revision || ticket!==generation)return
    const changed=targetPreview.value && JSON.stringify(targetPreview.value.targets)!==JSON.stringify(latest.targets)
    targetPreview.value=latest
    if(!start || !latest.targets.length)return
    if(changed){error.value='Assignments changed. Review the preview again.';return}
    const created=await invoke('create_match_tasks',{...captured,expected:latest.targets})
    if(ticket!==generation)return
    if(created.ids.length){
      queued.value=true
      await broadcast('reload_tasks',{})
      emit('notice','Account matching tasks created: '+created.ids.length)
    }
    if(created.errors.length || !created.ids.length)error.value=created.errors.join(' · ') || 'No tasks were created'
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

async function inspect(row) {
  const ticket=show('review')
  task.value=row
  result.value=null
  selected.value=[]
  try{
    const response=await invoke('account_match_review',{id:row.id})
    if(ticket!==generation)return
    result.value=response
    if(!response)error.value='There are no reading results for this task yet.'
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

async function confirm(){
  if(!canConfirm.value)return
  const ticket=generation
  busy.value=true
  error.value=''
  try{
    await invoke('confirm_account_match',{id:task.value.id,token:result.value.token,selected:[...selected.value]})
    if(ticket!==generation)return
    result.value.phase='queued'
    emit('notice','Account assignments will be checked again before saving')
    await broadcast('reload_tasks',{})
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

function close(){
  if(busy.value)return
  generation++
  dialog.value.close()
}
defineExpose({open,inspect})
</script>

<template>
  <dialog ref="dialog" aria-labelledby="match-title" @cancel.prevent="close">
    <h2 id="match-title">Match accounts</h2>
    <template v-if="mode==='setup'">
      <fieldset :disabled="busy||queued">
        <label>Platform <select v-model="form.platform" @change="platformChanged">
          <option v-for="platform in platforms" :key="platform" :value="platform">{{platformNames[platform]}}</option>
        </select></label>
        <fieldset><legend>Devices</legend>
          <p v-if="!available.length">No devices available.</p>
          <label v-for="phone in available" :key="phone.serial"><input type="checkbox" v-model="serials" :value="physical(phone)">{{phone.model}} · {{physical(phone)}}</label>
        </fieldset>
        <label>Packages <input v-model="form.packages" placeholder="Platform package"></label>
        <label>Clone prefix <input v-model="form.prefix"></label>
        <label><input type="checkbox" v-model="form.rotate"> Rotate IP before scan</label>
        <label><input type="checkbox" v-model="form.close"> Close app after scan</label>
        <label>Pre-task script <select v-model="form.hook">
          <option value="">No script</option>
          <option v-if="form.hook && !scripts.some(s=>String(s.id)===String(form.hook))" :value="form.hook">Deleted Script #{{form.hook}}</option>
          <option v-for="script in scripts" :key="script.id" :value="script.id">{{script.name}}{{script.enabled?'':' (off)'}}</option>
        </select></label>
        <template v-if="form.hook">
          <label>Wait (s) <input type="number" min="0" max="600" v-model.number="form.wait"></label>
          <label><input type="checkbox" v-model="form.continueOnError"> Continue with script error</label>
        </template>
        <fieldset><legend>Time between tasks (min)</legend>
          <input aria-label="Minimum" type="number" min="0" max="1440" v-model.number="form.min">
          <input aria-label="Maximum" type="number" min="0" max="1440" v-model.number="form.max">
        </fieldset>
      </fieldset>
      <template v-if="targetPreview">
        <p v-if="!targetPreview.targets.length">No eligible assignments.</p>
        <ul v-else>
          <li v-for="target in targetPreview.targets" :key="target.serial+'|'+(target.package??target.prefix)">
            {{taskDeviceLabel(phones,target.serial)}} · {{target.package ?? ('Clones '+target.prefix)}} · Android {{target.user ?? 'current-user'}}
          </li>
        </ul>
        <p v-for="issue in targetPreview.issues.errors" :key="issue">{{issue}}</p>
      </template>
      <div class="buttons">
        <button :disabled="busy||queued||!serials.length" @click="plan(false)">Preview</button>
        <button :disabled="busy||queued||!serials.length" @click="plan(true)">Run</button>
        <button v-if="queued" @click="close();emit('tasks')">View tasks</button>
      </div>
    </template>
    <template v-else-if="result">
      <p>{{taskDeviceLabel(phones,result.payload.target.serial)}} · {{result.payload.target.package}} · Android {{result.payload.android_user}}</p>
      <p v-if="result.phase==='queued'||result.phase==='validating'">Re-reading is expected before saving.</p>
      <p v-else-if="result.phase==='applied'">Confirmed links retained.</p>
      <p v-else-if="result.phase==='stale'">Suggestions are outdated. Repeat reading in the task queue.</p>
      <p v-if="!result.payload.complete">The list is partially read.</p>
      <table>
        <thead><tr><th>Profile</th><th>Previous assignment</th><th>Proposed action</th></tr></thead>
        <tbody>
          <tr v-for="proposal in result.payload.proposals" :key="proposal.handle">
            <td>@{{proposal.handle}}</td>
            <td>{{proposal.previous?.username || '—'}}<template v-if="proposal.previous?.serial"> · {{proposal.previous.serial}} · {{proposal.previous.package||'default package'}}<template v-if="proposal.previous.android_user!=null"> · Android {{proposal.previous.android_user}}</template></template></td>
            <td>
              <label v-if="result.phase==='ready' && applicable(proposal)">
                <input type="checkbox" v-model="selected" :value="proposal.handle" :disabled="busy">{{actions[proposal.action]}}
              </label>
              <span v-else-if="result.phase==='applied' && applicable(proposal)">
                {{result.payload.selected.includes(proposal.handle)?'Saved':'Skipped'}}
              </span>
              <span v-else>{{actions[proposal.action]}}</span>
            </td>
          </tr>
        </tbody>
      </table>
      <p v-if="result.phase==='ready'">Before saving, Matrih+ will read the list on the device again.</p>
      <button v-if="result.phase==='ready'" :disabled="!canConfirm" @click="confirm">Confirm selected</button>
      <button v-else-if="result.phase==='queued'||result.phase==='validating'" :disabled="busy" @click="inspect(task)">Refresh results</button>
    </template>
    <p v-if="error" role="alert">{{error}}</p>
    <button :disabled="busy" @click="close">Close</button>
  </dialog>
  <TaskLaunchWarnings ref="warnings" :phones="phones" :version="()=>revision" @notice="error=$event" @devices="emit('devices',$event)" />
</template>

<style scoped>
dialog{width:min(46rem, calc(100vw - 3rem));max-height:85vh;overflow:auto}
label{display:block;margin:.4rem 0}
fieldset{margin:.7rem 0}
.buttons{display:flex;gap:.5rem;margin:.8rem 0}
table{width:100%;border-collapse:collapse;margin:.8rem 0}
td,th{text-align:left;padding:.5rem;border-bottom:1px solid #80808066}
</style>
