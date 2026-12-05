<script setup>
import {computed, ref, watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {copyParameters, hookWait, taskDeviceLabel} from './taskPresentation'
import TaskLaunchWarnings from './TaskLaunchWarnings.vue'
import CommentCompose from './CommentCompose.vue'

const props=defineProps({phones:Array,platforms:Array,login:Boolean,followBack:Boolean,profileActions:Boolean,unfollowAll:Boolean})
const titleId=computed(()=>props.unfollowAll?'unfollow-all-title':props.profileActions?'profile-actions-title':props.followBack?'follow-back-title':props.login?'account-login-title':'account-switch-title')
const emit=defineEmits(['notice','tasks','devices'])
const dialog=ref(), warnings=ref(), form=ref({}), serials=ref([])
const accounts=ref([]), scripts=ref([]), preview=ref(null), queued=ref(false), busy=ref(false), error=ref('')
const scanId=ref(null), batchTask=ref(null)
const platformNames={instagram:'Instagram',threads:'Threads'}
const defaultPackages={instagram:['com.instagram.android'],threads:['com.instagram.barcelona']}
const physical=phone=>phone.real_serial || phone.serial
const available=computed(()=>props.phones.filter(phone=>phone.state==='device' || !phone.state))
const included=computed(()=>accounts.value.filter(account=>available.value.some(phone=>
  serials.value.includes(phone.serial) && account.serial===physical(phone))))
let revision=0, generation=0, accountRequest=0, copied=false
watch([form,serials],()=>{revision++;preview.value=null},{deep:true,flush:'sync'})

function completeFollowSettings(settings) {
  return typeof settings.enable_send_message==='boolean' && typeof settings.message_content==='string' &&
    typeof settings.insert_emoji==='boolean' && Number.isInteger(settings.max_follow_count) &&
    settings.max_follow_count>=1 && settings.max_follow_count<=10000
}

function completeProfileAction(job) {
  return ['follow','unfollow'].includes(job?.action) && ['search','direct'].includes(job?.method) &&
    typeof job.recipient==='string' && !!job.recipient.trim() && Number.isInteger(job.target?.account_id) &&
    typeof job.target.package==='string' && !!job.target.package && Number.isInteger(job.target.android_user) &&
    typeof job.target.serial==='string' && typeof job.target.username==='string' &&
    typeof job.options?.platform==='string'
}

async function loadAccounts(platform,ticket) {
  const request=++accountRequest
  const rows=await invoke('list_switch_accounts',{platform})
  if (ticket===generation && request===accountRequest && platform===form.value.platform)accounts.value=rows ?? []
}

async function open(selection=[],row=null) {
  const ticket=++generation
  copied=!!row
  busy.value=true
  queued.value=false
  batchTask.value=null
  preview.value=null
  error.value=''
  accounts.value=[]
  if(!dialog.value.open)dialog.value.showModal()
  try {
    const [prefs, snapshot, list, savedFollow]=await Promise.all([
      invoke('load_launch_options'),
      row ? copyParameters(invoke,row) : null,
      invoke('list_warmup_scripts').catch(()=>[]),
      props.followBack ? invoke('load_follow_back_settings') : null,
    ])
    if(ticket!==generation)return
    const raw={...row?.config,...snapshot}
    const actionJob=completeProfileAction(raw.profile_action)?raw.profile_action:null
    const options=(props.profileActions?actionJob?.options:props.followBack?raw.follow_back_options:props.login?raw.login_options:raw.switch_options) || {}
    const target=props.profileActions?actionJob?.target:props.followBack?raw.follow_back_target:props.login?raw.login_target:raw.switch_target
    const follow=props.followBack ? (row ? raw.follow_back_settings : savedFollow) || {} : {}
    const reviewLegacySettings=props.followBack && copied && !completeFollowSettings(follow)
    const limit=Number(follow.max_follow_count ?? 20)
    const platform=row?.platform || props.platforms[0]
    if (!props.platforms.includes(platform))throw Error('Platform unavailable')
    form.value={
      platform, mode:row||props.profileActions||props.unfollowAll?'account':'all', account:target?.account_id ?? '',
      previousTarget:props.profileActions && target?{...target}:null,
      action:(actionJob?.action ?? row?.script)==='unfollow'?'unfollow':'follow',
      access:actionJob?.method==='direct'?'direct':row && !actionJob?'':'search',
      list:actionJob?.recipient ?? (Array.isArray(raw.target_users)?raw.target_users.filter(name=>typeof name==='string').join('\n'):
        typeof raw.target_user==='string'?raw.target_user:''),
      packages:(target?[target.package]:options.official_packages ?? prefs?.officialPackagesByPlatform?.[platform] ?? defaultPackages[platform]).join(', '),
      prefix:target?'':options.clone_package_prefix ?? prefs?.clonePackagePrefixByPlatform?.[platform] ?? '',
      method:(options.switch_account_method ?? ((props.followBack||props.profileActions||props.unfollowAll)?prefs?.switch_account_method:null))==='settings'?'settings':'profile',
      close:options.close_app ?? prefs?.close_app ?? true, rotate:options.rotate_proxy ?? prefs?.rotate_proxy ?? false,
      min:options.min_interval ?? prefs?.task_interval?.[0] ?? 0, max:options.max_interval ?? prefs?.task_interval?.[1] ?? 0,
      hook:options.before_task_custom_script_id ?? prefs?.before_task_script_id ?? '',
      wait:options.before_task_wait_secs ?? prefs?.before_task_wait_secs ?? 0,
      continueOnError:options.before_task_continue_on_error ?? prefs?.before_task_continue_on_error ?? false,
      unfollowLimit:props.unfollowAll?(Number(prefs?.max_unfollow_count)||0):0,
      startup:options.dialog_wait_time ?? prefs?.dialog_wait_time ?? 0,
      follow:{max_follow_count:Number.isInteger(limit)?Math.max(1,Math.min(10000,limit)):20,
        enable_send_message:follow.enable_send_message===true,message_content:typeof follow.message_content==='string'?follow.message_content:'',
        insert_emoji:follow.insert_emoji===true},
      reviewLegacySettings, legacySettingsConfirmed:false,
      packageSettings:prefs?.officialPackagesByPlatform ?? {},
      prefixSettings:prefs?.clonePackagePrefixByPlatform ?? {},
    }
    serials.value=[...new Set(available.value.filter(phone=>selection.includes(phone.serial)||selection.includes(physical(phone))).map(phone=>phone.serial))]
    scripts.value=list
    if(row && !target)error.value='There\'s no validated assignment in the old task. Select an account.'
    if(props.profileActions && row && !actionJob)error.value='Check the action and list, select the transition method and account.'
    await loadAccounts(platform,ticket)
  }catch(errorValue){if(ticket===generation)error.value=String(errorValue)}
  finally{if(ticket===generation)busy.value=false}
}

async function changePlatform() {
  const ticket=generation
  const platform=form.value.platform
  form.value.account=''
  form.value.previousTarget=null
  form.value.method='profile'
  form.value.packages=(form.value.packageSettings[platform] ?? defaultPackages[platform]).join(', ')
  form.value.prefix=form.value.prefixSettings[platform] ?? ''
  accounts.value=[]
  try{await loadAccounts(platform,ticket)}
  catch(errorValue){if(ticket===generation)error.value=String(errorValue)}
}

function request() {
  const value=form.value
  return {serials:serials.value.slice(), ...(props.followBack?{settings:{...value.follow}}:{}),
    ...(props.profileActions?{action:value.action,accessMethod:value.access,list:value.list,previousTarget:value.previousTarget}:{}), options:{
    platform:value.platform, account_id:value.mode==='account'?Number(value.account):null,
    official_packages:value.packages.split(',').map(pkg=>pkg.trim()).filter(Boolean),clone_package_prefix:value.prefix.trim(),
    switch_account_method:value.method, rotate_proxy:!!value.rotate,close_app:!!value.close,
    min_interval:Number(value.min)||0,max_interval:Number(value.max)||0,
    before_task_custom_script_id:Number(value.hook)||null,before_task_wait_secs:hookWait(value.wait),
    before_task_continue_on_error:!!value.continueOnError,dialog_wait_time:Number(value.startup)||0,
  }}
}
const canPreview=computed(()=>!!serials.value.length && (form.value.mode!=='account' ||
  included.value.some(account=>account.id===form.value.account)) &&
  (!props.profileActions || !!form.value.list?.trim() && !!form.value.access) &&
  (!props.unfollowAll || form.value.platform!=='threads' || Number.isSafeInteger(form.value.unfollowLimit)&&form.value.unfollowLimit>=0) &&
  (!props.followBack ||
  (!form.value.reviewLegacySettings || form.value.legacySettingsConfirmed) &&
  Number.isInteger(form.value.follow?.max_follow_count) && form.value.follow.max_follow_count>=1 && form.value.follow.max_follow_count<=10000 &&
  (!form.value.follow.enable_send_message || !!form.value.follow.message_content.trim())))

function accountChanged() {
  const account=included.value.find(row=>row.id===form.value.account)
  if(form.value.previousTarget && account?.id!==form.value.previousTarget.account_id)form.value.previousTarget=null
  if(account){form.value.packages=account.package;form.value.prefix=''}
}

function reassignProfileAction() {
  form.value.previousTarget=null
  error.value=''
}

async function stopScan() {
  const id=scanId.value
  if (!id) return
  scanId.value=null
  preview.value=null
  error.value='Gathering stopped'
  try { await invoke('stop_unfollow_all_scan',{scanId:id}) }
  catch(e){error.value=String(e)}
}

async function stopBatch() {
  if (!batchTask.value) return
  try {
    await invoke('cancel_warmup_task',{id:batchTask.value})
    batchTask.value=null
    emit('notice','Series stopped')
  } catch(e){error.value=String(e)}
}

async function run(start) {
  if (busy.value || queued.value || !canPreview.value)return
  const proof=preview.value
  if(start && (props.unfollowAll ? !proof?.token || !proof.task_count :
    !proof?.plan?.targets?.length || props.profileActions && !proof.plan.recipients?.length))return
  const ticket=generation, version=revision
  const captured=request(), options=captured.options
  busy.value=true
  error.value=''
  try {
    if (props.unfollowAll) {
      const launch={...captured,max_unfollow_count:form.value.platform==='threads'?form.value.unfollowLimit:0}
      if (!start) {
        const id=crypto.randomUUID()
        preview.value=null
        scanId.value=id
        const next=await invoke('preview_unfollow_all',{request:launch,scanId:id})
        if(ticket===generation && version===revision && scanId.value===id)preview.value=next
        return
      }
      if (!await warnings.value.check({serials:captured.serials,platform:options.platform,multi:false},options))return
      if(ticket!==generation||version!==revision)return
      const created=await invoke('create_unfollow_all',{request:launch,token:proof.token})
      if(ticket!==generation)return
      if(created.ids.length){
        batchTask.value=created.ids[0]
        queued.value=true
        emit('notice','Lined up: '+created.ids.length)
        try {
          await invoke('save_launch_options',{changes:{
            ...(options.platform==='threads'?{max_unfollow_count:launch.max_unfollow_count}:{}),
            close_app:options.close_app,rotate_proxy:options.rotate_proxy,task_interval:[options.min_interval,options.max_interval],
            switch_account_method:options.switch_account_method,before_task_script_id:options.before_task_custom_script_id,
            before_task_wait_secs:options.before_task_wait_secs,before_task_continue_on_error:options.before_task_continue_on_error,
          }})
        } catch (errorValue) {error.value='Tasks set. General settings not saved: '+String(errorValue)}
      }else error.value='No tasks were created'
      return
    }
    if (!start) {
      const next=await invoke(props.profileActions?'preview_profile_actions':props.followBack?'preview_follow_back':props.login?'preview_account_login':'preview_switch_account',captured)
      if(props.followBack && !copied && ticket===generation && version===revision)await invoke('save_follow_back_settings',{settings:captured.settings})
      if(ticket===generation && version===revision)preview.value=next
      return
    }
    if (!await warnings.value.check({serials:captured.serials,platform:options.platform,multi:false},options))return
    if (ticket!==generation || version!==revision)return
    const created=await invoke(props.profileActions?'create_profile_actions':props.followBack?'create_follow_back':props.login?'create_account_login':'create_switch_account',{...captured,token:proof.token})
    if(ticket!==generation)return
    preview.value=null
    if (created.ids.length) {
      queued.value=true
      emit('notice',(props.profileActions?'Lined up: ':props.followBack?'Responsive Follow Tasks: ':props.login?'Entry tasks are created: ':'Switching tasks are created: ')+created.ids.length)
      try {
        const prefs=await invoke('load_launch_options') || {}
        await invoke('save_launch_options',{changes:{
          ...(!props.profileActions?{
            officialPackagesByPlatform:{...prefs.officialPackagesByPlatform,[options.platform]:options.official_packages},
            clonePackagePrefixByPlatform:{...prefs.clonePackagePrefixByPlatform,[options.platform]:options.clone_package_prefix},
          }:{}),
          close_app:options.close_app,rotate_proxy:options.rotate_proxy,task_interval:[options.min_interval,options.max_interval],
          ...((props.followBack||props.profileActions||props.unfollowAll)?{switch_account_method:options.switch_account_method}:{}),
          before_task_script_id:options.before_task_custom_script_id,before_task_wait_secs:options.before_task_wait_secs,
          before_task_continue_on_error:options.before_task_continue_on_error,
        }})
      }catch(errorValue){error.value='Tasks set. General settings not saved: '+String(errorValue)}
    }
    if(created.errors.length || !created.ids.length)error.value=[error.value,...created.errors].filter(Boolean).join(' · ') || 'No tasks were created'
  }catch(errorValue){if(ticket===generation){error.value=String(errorValue);if(start)preview.value=null}}
  finally{if(ticket===generation){busy.value=false;scanId.value=null}}
}
function close() {
  if(busy.value)return
  if(props.followBack && !copied && !queued.value && Number.isInteger(form.value.follow?.max_follow_count) &&
    form.value.follow.max_follow_count>=1 && form.value.follow.max_follow_count<=10000) {
    invoke('save_follow_back_settings',{settings:{...form.value.follow}}).catch(errorValue=>emit('notice',String(errorValue)))
  }
  generation++
  dialog.value.close()
}
function openTasks(){close();emit('tasks')}
defineExpose({open})
</script>

<template>
  <dialog ref="dialog" :aria-labelledby="titleId" @cancel.prevent="close">
    <h2 :id="titleId">{{unfollowAll?'Unfollow everyone':profileActions?'Follow or unfollow from a list':followBack?'Follow back':login?'Log in to saved accounts':'Switching accounts'}}</h2>
    <p v-if="login">To log in, select a saved account. If the application requests a code or security check, complete this step manually.</p>
    <fieldset :disabled="busy||queued">
      <label>Platform <select v-model="form.platform" @change="changePlatform">
        <option v-for="platform in platforms" :key="platform" :value="platform">{{platformNames[platform]}}</option>
      </select></label>
      <fieldset><legend>Devices</legend>
        <p v-if="!available.length">No devices available.</p>
        <label v-for="phone in available" :key="phone.serial">
          <input type="checkbox" v-model="serials" :value="phone.serial"> {{phone.model}} · {{physical(phone)}}
        </label>
      </fieldset>
      <label v-if="!profileActions&&!unfollowAll">Purpose <select v-model="form.mode">
        <option value="all">All suitable linked accounts</option>
        <option value="account">One saved account</option>
      </select></label>
      <label v-if="form.mode==='account'">Account <select v-model="form.account" aria-label="Account" @change="accountChanged">
        <option value="">Select an account</option>
        <option v-for="account in included" :key="account.id" :value="account.id">@{{account.username}} · {{taskDeviceLabel(phones,account.serial)}} · {{account.package}}</option>
      </select></label>
      <div v-if="profileActions && form.previousTarget">
        <p>Initial assignment · @{{form.previousTarget.username}} · {{form.previousTarget.package}} · Android {{form.previousTarget.android_user}}</p>
        <button type="button" @click="reassignProfileAction">Reassign account</button>
      </div>
      <label>Packages <input v-model="form.packages" placeholder="Comma packages"></label>
      <label>Clone prefix <input v-model="form.prefix"></label>
      <fieldset v-if="profileActions">
        <legend>List action</legend>
        <label>Action <select v-model="form.action" aria-label="Action"><option value="follow">Follow</option><option value="unfollow">Unfollow</option></select></label>
        <label>Targeted accounts <textarea v-model="form.list" rows="5" placeholder="@alice&#10;@bob" /></label>
        <label>Transition <select v-model="form.access">
          <option v-if="!form.access" value="">Choose a way</option>
          <option value="search">Searching for a name</option><option value="direct">Direct reference</option>
        </select></label>
        <label>Switching method <select v-model="form.method"><option value="profile">Profile</option><option value="settings">From the settings</option></select></label>
      </fieldset>
      <fieldset v-if="followBack && form.follow">
        <legend>Follow and communication</legend>
        <label>Limit of attempts on the account <input type="number" min="1" max="10000" v-model.number="form.follow.max_follow_count"></label>
        <label><input type="checkbox" v-model="form.follow.enable_send_message"> Send a message after a new follow</label>
        <label>Text of the communication <textarea v-model="form.follow.message_content" rows="4" /></label>
        <CommentCompose v-model="form.follow.message_content" field="dm_plain" :platform="form.platform" />
        <label><input type="checkbox" v-model="form.follow.insert_emoji"> Add an emoji</label>
        <template v-if="form.reviewLegacySettings">
          <p role="status">In the old task, not all settings are saved. Check the limit, the message, the text and the emoji.</p>
          <label><input type="checkbox" v-model="form.legacySettingsConfirmed"> Confirm these settings for the duplicate</label>
        </template>
        <label>Switching method <select v-model="form.method"><option value="profile">Profile</option><option value="settings">From the settings</option></select></label>
      </fieldset>
      <template v-if="unfollowAll">
        <label v-if="form.platform==='threads'">Maximum number of replies <input type="number" min="0" step="1" v-model.number="form.unfollowLimit"> • 0 without limit</label>
        <label>Switching method <select v-model="form.method"><option value="profile">Profile</option><option value="settings">From the settings</option></select></label>
      </template>
      <label><input type="checkbox" v-model="form.rotate"> Changing IP before the task</label>
      <label><input type="checkbox" v-model="form.close"> {{followBack||profileActions||unfollowAll?'Close app when the task ends':'Close the application after verification'}}</label>
      <fieldset><legend>Time between tasks (min)</legend>
        <label>Minimum <input type="number" min="0" max="1440" v-model.number="form.min"></label>
        <label>Maximum <input type="number" min="0" max="1440" v-model.number="form.max"></label>
      </fieldset>
      <label>Prescription <select v-model="form.hook">
        <option value="">Without a pre-script</option>
        <option v-for="script in scripts" :key="script.id" :value="script.id" :disabled="!script.enabled">{{script.name}}</option>
        <option v-if="form.hook && !scripts.some(script=>script.id===form.hook)" :value="form.hook">Scenario #{{form.hook}} remotely</option>
      </select></label>
      <template v-if="form.hook">
        <label>Waiting after the pre-scenario, c <input type="number" min="0" max="600" v-model.number="form.wait"></label>
        <label><input type="checkbox" v-model="form.continueOnError"> Continue with a prescient error</label>
      </template>
    </fieldset>
    <div v-if="unfollowAll && preview" aria-live="polite">
      <p>@{{preview.target.username}} · {{taskDeviceLabel(phones,preview.target.serial)}} · {{preview.target.package}} · Android {{preview.target.android_user}}</p>
      <p v-if="!preview.snapshot.complete" role="status">{{preview.snapshot.reason}}. Read it {{preview.snapshot.names.length}}{{preview.snapshot.total==null?'':' of '+preview.snapshot.total}}.</p>
      <p v-else-if="preview.task_count">Task after confirmation · {{preview.task_count}} of {{preview.snapshot.names.length}}</p>
      <p v-else>No subscriptions.</p>
      <ol v-if="preview.snapshot.names.length" class="unfollow-targets">
        <li v-for="(name,index) in preview.snapshot.names" :key="name">@{{name}}<span v-if="preview.snapshot.complete&&index>=preview.task_count"> • off-limits</span></li>
      </ol>
    </div>
    <div v-else-if="preview" aria-live="polite">
      <template v-if="profileActions">
        <p>{{preview.plan.action==='follow'?'Follow':'Unfollow'}} · {{preview.plan.options.platform==='threads'?'Threads':'Instagram'}} · {{preview.plan.method==='search'?'Searching for a name':'Direct reference'}}</p>
        <p v-if="preview.plan.recipients.length">Goals {{preview.plan.recipients.map(name=>'@'+name).join(', ')}}</p>
        <p v-else>There are no target profiles for staging.</p>
      </template>
      <p v-if="followBack">Do {{preview.plan.settings.max_follow_count}} Trying to get an account. {{preview.plan.settings.enable_send_message?'Personal messages are on.':'Personal messages are off.'}}</p>
      <ul v-if="preview.plan.targets.length">
        <li v-for="target in preview.plan.targets" :key="target.account_id">
          @{{target.username}} · {{taskDeviceLabel(phones,target.serial)}} · {{target.package}} · Android {{target.android_user}}
        </li>
      </ul>
      <p v-else>No suitable assignments.</p>
      <p v-for="(message,index) in preview.issues.errors" :key="index">{{message}}</p>
    </div>
    <p v-if="error" role="alert">{{error}}</p>
    <footer>
      <button v-if="queued" @click="openTasks">View tasks</button>
      <button v-else :disabled="busy||!canPreview" @click="run(false)">Preview</button>
      <button v-if="unfollowAll && scanId" @click="stopScan">Stop collecting</button>
      <button v-if="unfollowAll && batchTask" @click="stopBatch">Stop batch</button>
      <button v-if="!queued" :disabled="busy||(unfollowAll? !preview?.token || !preview.task_count :
        !preview?.plan?.targets?.length || profileActions&&!preview?.plan?.recipients?.length)" @click="run(true)">queue up</button>
      <button :disabled="busy" @click="close">Close</button>
    </footer>
  </dialog>
  <TaskLaunchWarnings ref="warnings" :phones="phones" :version="()=>revision" @notice="emit('notice',$event)" @devices="emit('devices',$event)" />
</template>

<style scoped>
.unfollow-targets { max-height: 16rem; overflow: auto }
</style>
