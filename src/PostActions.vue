<script setup>
import {computed,ref,watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import TaskLaunchWarnings from './TaskLaunchWarnings.vue'
import {copyParameters,hookWait,taskDeviceLabel} from './taskPresentation'

const props=defineProps({phones:Array,platforms:Array})
const emit=defineEmits(['notice','tasks','devices'])
const labels={view:'View',like:'Like it. Like it',favorite:'Save',comment:'Add a comment',repost:'Repost'}
const names={instagram:'Instagram',threads:'Threads'}
const dialog=ref(),warnings=ref(),form=ref({}),phones=ref([]),accounts=ref([]),scripts=ref([])
const proof=ref(null),busy=ref(false),queued=ref(false),error=ref('')
let revision=0,generation=0,accountRequest=0
watch([form,phones],()=>{revision++;proof.value=null},{deep:true,flush:'sync'})
const physical=phone=>phone.real_serial || phone.serial
const available=computed(()=>props.phones.filter(phone=>phone.state==='device'||!phone.state))
const actors=computed(()=>accounts.value.filter(account=>available.value.some(phone=>phones.value.includes(phone.serial)&&physical(phone)===account.serial)))
const choices=computed(()=>Object.entries(labels).filter(([key])=>key!=='repost'||form.value.platform==='threads'))
const canPreview=computed(()=>!!form.value.list?.trim() && form.value.actions?.length>0 &&
  actors.value.some(account=>account.id===form.value.account) && (
    !form.value.actions.includes('comment') || !!form.value.comment.trim()) && (
    !form.value.actions.includes('view') || [form.value.minView,form.value.maxView].every(sec=>Number.isSafeInteger(sec)&&sec>0) &&
    form.value.minView<=form.value.maxView))

function savedJob(job,key) {
  return job && key===job.action && Object.hasOwn(labels,job.action) && props.platforms.includes(job.options?.platform) &&
    typeof job.post?.url==='string' && typeof job.post.code==='string' && Number.isInteger(job.target?.account_id) &&
    typeof job.target.serial==='string' && typeof job.target.username==='string' && typeof job.target.package==='string' &&
    Number.isInteger(job.target.android_user) && (key!=='view'||Number.isSafeInteger(job.view_seconds)&&job.view_seconds>0) &&
    (key!=='comment'||typeof job.comment==='string'&&!!job.comment.trim())
}

async function loadAccounts(platform,ticket) {
  const sequence=++accountRequest
  const rows=await invoke('list_switch_accounts',{platform})
  if(ticket===generation && accountRequest===sequence && form.value.platform===platform)accounts.value=rows??[]
}

async function open(selected=[],row=null) {
  const ticket=++generation
  busy.value=true;queued.value=false;error.value='';proof.value=null;accounts.value=[]
  if(!dialog.value.open)dialog.value.showModal()
  try {
    const [prefs, snapshot, custom]=await Promise.all([invoke('load_launch_options'),row?copyParameters(invoke,row):null,
      invoke('list_warmup_scripts').catch(()=>[])])
    if(ticket!==generation)return
    const raw={...row?.config,...snapshot}
    const job=savedJob(raw.post_action,row?.script)?raw.post_action:null
    const options=job?.options??{}
    const platform=job?.options.platform??row?.platform??props.platforms[0]
    if(!props.platforms.includes(platform))throw Error('Platform unavailable')
    const list=job?.post.url??(Array.isArray(raw.target_post_urls)?raw.target_post_urls.filter(url=>typeof url==='string').join('\n'):
      typeof raw.target_post_url==='string'?raw.target_post_url:'')
    form.value={platform,account:job?.target.account_id??'',previous:job?.target??null,list,
      actions:job?[job.action]:row&&Object.hasOwn(labels,row.script)?[row.script]:[],
      minView:job?.view_seconds||10,maxView:job?.view_seconds||10,comment:job?.comment??'',order:'random',emoji:false,
      method:(options.switch_account_method??prefs?.switch_account_method)==='settings'?'settings':'profile',
      close:options.close_app??prefs?.close_app??true,rotate:options.rotate_proxy??prefs?.rotate_proxy??false,
      min:options.min_interval??prefs?.task_interval?.[0]??0,max:options.max_interval??prefs?.task_interval?.[1]??0,
      hook:options.before_task_custom_script_id??prefs?.before_task_script_id??'',
      wait:options.before_task_wait_secs??prefs?.before_task_wait_secs??0,
      continueOnError:options.before_task_continue_on_error??prefs?.before_task_continue_on_error??false,
      startup:options.dialog_wait_time??prefs?.dialog_wait_time??0}
    phones.value=available.value.filter(phone=>selected.includes(phone.serial)||selected.includes(physical(phone))).map(phone=>phone.serial)
    scripts.value=custom??[]
    if(row&&!job)error.value='The old task doesn\'t have a full purpose. Check the link, the action, and select an account.'
    await loadAccounts(platform,ticket)
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

async function changePlatform() {
  form.value.account='';form.value.previous=null
  form.value.actions=form.value.actions.filter(key=>key!=='repost'||form.value.platform==='threads')
  accounts.value=[]
  try{await loadAccounts(form.value.platform,generation)}catch(e){error.value=String(e)}
}

function reassign(){form.value.previous=null;error.value=''}
function accountChanged(){if(form.value.account!==form.value.previous?.account_id)reassign()}

function request() {
  const f=form.value
  const actor=actors.value.find(account=>account.id===f.account)
  return {serials:phones.value.slice(),actions:choices.value.map(([key])=>key).filter(key=>f.actions.includes(key)),
    list:f.list,settings:{view_durations:[f.minView,f.maxView],comment_content:f.comment,comment_order:f.order,insert_emoji:f.emoji},
    previous_target:f.previous,options:{platform:f.platform,account_id:f.account,official_packages:[actor.package],clone_package_prefix:'',
      switch_account_method:f.method,close_app:f.close,rotate_proxy:f.rotate,min_interval:Number(f.min)||0,max_interval:Number(f.max)||0,
      before_task_custom_script_id:Number(f.hook)||null,before_task_wait_secs:hookWait(f.wait),
      before_task_continue_on_error:f.continueOnError,dialog_wait_time:Number(f.startup)||0}}
}

async function run(create) {
  if(busy.value || queued.value || !canPreview.value)return
  const saved=proof.value
  if(create&&!saved?.plan?.targets?.length)return
  const ticket=generation,version=revision,captured=request()
  busy.value=true;error.value=''
  try {
    if(!create) {
      const next=await invoke('preview_post_actions',{request:captured})
      if(ticket===generation&&version===revision)proof.value=next
      return
    }
    if(!await warnings.value.check({serials:captured.serials,platform:captured.options.platform,multi:false},captured.options))return
    if(ticket!==generation||version!==revision)return
    const created=await invoke('create_post_actions',{request:captured,token:saved.token})
    if(ticket!==generation)return
    proof.value=null
    if(created.ids.length){queued.value=true;emit('notice','Lined up: '+created.ids.length)}
    error.value=created.errors?.join(' · ')||(!queued.value?'No tasks were created':'')
  }catch(e){if(ticket===generation){error.value=String(e);if(create)proof.value=null}}
  finally{if(ticket===generation)busy.value=false}
}

function close(){if(!busy.value){generation++;dialog.value.close()}}
function openTasks(){close();emit('tasks')}
defineExpose({open})
</script>

<template>
  <dialog ref="dialog" aria-labelledby="post-actions-title" @cancel.prevent="close">
    <h2 id="post-actions-title">Post actions</h2>
    <fieldset :disabled="busy||queued">
      <label>Platform <select v-model="form.platform" @change="changePlatform"><option v-for="platform in platforms" :key="platform" :value="platform">{{names[platform]}}</option></select></label>
      <fieldset><legend>Devices</legend>
        <p v-if="!available.length">No devices available.</p>
        <label v-for="phone in available" :key="phone.serial"><input type="checkbox" v-model="phones" :value="phone.serial"> {{phone.model}} · {{physical(phone)}}</label>
      </fieldset>
      <label>Executive <select v-model="form.account" aria-label="Executive" @change="accountChanged">
        <option value="">Select a saved account</option>
        <option v-for="actor in actors" :key="actor.id" :value="actor.id">@{{actor.username}} · {{taskDeviceLabel(props.phones,actor.serial)}} · {{actor.package}}</option>
      </select></label>
      <div v-if="form.previous">
        <p>Initial assignment · @{{form.previous.username}} · {{form.previous.package}} · Android {{form.previous.android_user}}</p>
        <button type="button" @click="reassign">Reassign account</button>
      </div>
      <label>References to publications <textarea v-model="form.list" rows="5" placeholder="One link to a line" /></label>
      <fieldset><legend>Actions</legend>
        <label v-for="[key,label] in choices" :key="key"><input type="checkbox" v-model="form.actions" :value="key"> {{label}}</label>
      </fieldset>
      <fieldset v-if="form.actions?.includes('view')"><legend>Viewing time, with</legend>
        <label>From <input type="number" min="1" step="1" v-model.number="form.minView"></label>
        <label>Do <input type="number" min="1" step="1" v-model.number="form.maxView"></label>
      </fieldset>
      <fieldset v-if="form.actions?.includes('comment')"><legend>New comment</legend>
        <label>Options for comment <textarea v-model="form.comment" rows="4" placeholder="One option per line" /></label>
        <label>All right <select v-model="form.order"><option value="random">Random</option><option value="sequential">Consistent</option></select></label>
        <label><input type="checkbox" v-model="form.emoji"> Add an emoji</label>
      </fieldset>
      <details><summary>Launch settings</summary>
        <label>How to switch accounts <select v-model="form.method"><option value="profile">Profile</option><option value="settings">From the settings</option></select></label>
        <label><input type="checkbox" v-model="form.rotate"> Changing IP before the task</label>
        <label><input type="checkbox" v-model="form.close"> Close app when the task ends</label>
        <fieldset><legend>Time between tasks (min)</legend>
          <label>Minimum <input type="number" min="0" max="1440" v-model.number="form.min"></label>
          <label>Maximum <input type="number" min="0" max="1440" v-model.number="form.max"></label>
        </fieldset>
        <label>Prescription <select v-model="form.hook"><option value="">Without a pre-script</option>
          <option v-for="script in scripts" :key="script.id" :value="script.id" :disabled="!script.enabled">{{script.name}}</option>
          <option v-if="form.hook&&!scripts.some(script=>script.id===form.hook)" :value="form.hook">Scenario #{{form.hook}} remotely</option>
        </select></label>
        <template v-if="form.hook">
          <label>Waiting after the pre-scenario, c <input type="number" min="0" max="600" v-model.number="form.wait"></label>
          <label><input type="checkbox" v-model="form.continueOnError"> Continue with a prescient error</label>
        </template>
      </details>
    </fieldset>
    <div v-if="proof" aria-live="polite">
      <p>{{names[proof.plan.options.platform]}} · {{proof.plan.links.length*proof.plan.actions.length*proof.plan.targets.length}} task</p>
      <ul><li v-for="target in proof.plan.targets" :key="target.account_id">@{{target.username}} · {{taskDeviceLabel(props.phones,target.serial)}} · {{target.package}} · Android {{target.android_user}}</li></ul>
      <p v-if="!proof.plan.targets.length">There are no suitable assignments.</p>
      <p>{{proof.plan.actions.map(key=>labels[key]).join(', ')}}</p>
      <p v-if="proof.plan.actions.includes('view')">
        Viewing {{proof.plan.settings.view_durations[0]===proof.plan.settings.view_durations[1] ?
          proof.plan.settings.view_durations[0]:proof.plan.settings.view_durations.join('–')}} s
      </p>
      <div v-if="proof.plan.actions.includes('comment')">
        <p>{{proof.plan.settings.comment_order==='sequential'?'Consistent selection of comment':'Random choice of comment'}}
          <span v-if="proof.plan.settings.insert_emoji">• with emoji</span></p>
        <ul><li v-for="(text,index) in proof.plan.settings.comment_content.split('\n').map(text=>text.trim()).filter(Boolean)" :key="index">{{text}}</li></ul>
      </div>
      <ul><li v-for="link in proof.plan.links" :key="link.code">{{link.url}}</li></ul>
      <p v-for="(message,index) in proof.issues.errors" :key="index">{{message}}</p>
    </div>
    <p v-if="error" role="alert">{{error}}</p>
    <footer>
      <button v-if="queued" @click="openTasks">View tasks</button>
      <button v-else :disabled="busy||!canPreview" @click="run(false)">Preview</button>
      <button v-if="!queued" :disabled="busy||!proof?.plan?.targets?.length" @click="run(true)">queue up</button>
      <button :disabled="busy" @click="close">Close</button>
    </footer>
  </dialog>
  <TaskLaunchWarnings ref="warnings" :phones="props.phones" :version="()=>revision" @notice="emit('notice',$event)" @devices="emit('devices',$event)" />
</template>

<style scoped>
textarea { display:block;width:100%;min-width:min(34rem,70vw) }
dialog { max-height:85vh;overflow:auto;overflow-wrap:anywhere }
details,fieldset { margin-block:.5rem }
</style>
