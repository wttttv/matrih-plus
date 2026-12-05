<script setup>
import { computed, reactive, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { emit as emitEvent } from '@tauri-apps/api/event'
import CommentCompose from './CommentCompose.vue'
import TaskLaunchWarnings from './TaskLaunchWarnings.vue'
import { copyParameters, hookWait, taskDeviceLabel } from './taskPresentation'

const props = defineProps({ phones: Array, boostComments: Boolean, threadsMessages: Boolean })
const guarded = props.boostComments || props.threadsMessages
const loadFields = props.threadsMessages ? 'load_threads_message_settings'
  : props.boostComments ? 'load_boost_comment_settings' : 'load_threads_profile'
const emit = defineEmits(['devices', 'notice'])
const dialog = ref(null), warnings = ref(null)
const fields = reactive({})
const platform = ref('threads')
const instagram = computed(() => platform.value === 'instagram')
const appName = computed(() => instagram.value ? 'Instagram' : 'Threads')
const commentDefaults = {
  target_comment_urls: '', enable_like_comment: false, enable_reply_comment: false,
  reply_contents: 'Great point!\nI agree!\nThanks for sharing!', insert_emoji: false, reply_order: 'random',
}
const submitted = ref(false)
const fixedUsername = ref(null)
const recipientFile = ref(false)
const titleId = props.threadsMessages ? 'threads-messages-title' : props.boostComments ? 'boost-comments-title' : 'account-profile-title'
const defaults = props.threadsMessages ? {target_users:'', message_content:''} : props.boostComments ? commentDefaults : { profile_order: 'random', nicknames: '', usernames: '', bios: '', link_urls: '', avatars_path: '', account_privacy: 'unchanged' }
const launch = reactive({})
const serials = ref([]), scripts = ref([])
const busy = ref(false), ready = ref(false), error = ref(''), preview = ref(null), messagePreview = ref(null)
const labels = { nicknames: 'Name', bios: 'Biography', link_urls: 'References', avatars_path: 'Avatar folder' }
const hasText = value => typeof value === 'string' && value.trim().length > 0
const changes = computed(() => {
  const selected = Object.entries(labels).filter(([key]) => hasText(fields[key])).map(([,label]) => label)
  if (instagram.value && hasText(fields.usernames)) selected.push('Username')
  if (instagram.value && ['private','public'].includes(fields.account_privacy)) selected.push('Privacy')
  return selected
})
let timer, launchTimer, saves = Promise.resolve(), launchSaves = Promise.resolve(), version = 0, opening = 0

function saveFields() {
  clearTimeout(timer)
  timer = null
  const draft = props.threadsMessages ? {...fields, recipient_file:recipientFile.value} : {...fields}
  saves = saves.catch(() => {}).then(() => props.threadsMessages ? invoke('save_threads_message_settings', { settings: draft })
    : props.boostComments ? invoke('save_boost_comment_settings', { settings: draft })
    : invoke('save_threads_profile', { changes: draft }))
  return saves
}
watch([fields, recipientFile], () => {
  if (!ready.value) return
  clearTimeout(timer)
  timer = setTimeout(() => saveFields().catch(e => { error.value = String(e) }), 400)
}, { deep: true, flush: 'sync' })
watch([fields, launch, serials, fixedUsername, recipientFile], () => { version++; preview.value = null; messagePreview.value = null }, { deep: true, flush: 'sync' })

function saveLaunch() {
  clearTimeout(launchTimer)
  launchTimer = null
  const { options } = input()
  const values = {
    officialPackagesByPlatform: { ...launch.savedPackages, [platform.value]: options.official_packages },
    clonePackagePrefixByPlatform: { ...launch.savedPrefixes, [platform.value]: options.clone_package_prefix },
    selectedPlatform: platform.value, enable_multi_account: options.enable_multi_account,
    switch_account_method: options.switch_account_method,
    task_interval: [options.min_interval, options.max_interval], close_app: options.close_app,
    rotate_proxy: options.rotate_proxy, before_task_script_id: options.before_task_custom_script_id ?? null,
    before_task_wait_secs: options.before_task_wait_secs ?? 0,
    before_task_continue_on_error: options.before_task_continue_on_error ?? false,
  }
  launchSaves = launchSaves.catch(() => {}).then(() => invoke('save_launch_options', { changes: values }))
  return launchSaves
}
watch(launch, () => {
  if (!ready.value) return
  clearTimeout(launchTimer)
  launchTimer = setTimeout(() => saveLaunch().catch(e => { error.value = String(e) }), 400)
}, { deep:true, flush:'sync' })

function resolveSerial(serial) {
  const id = String(serial ?? '').trim()
  return props.phones.find(phone => phone.serial === id)?.real_serial || id
}

async function open(selection, row, requestedPlatform = row?.platform ?? 'threads') {
  if (guarded && busy.value && dialog.value.open) return
  const ticket = ++opening
  if (ready.value) await Promise.all([timer ? saveFields() : saves, launchTimer ? saveLaunch() : launchSaves])
  if (ticket !== opening) return
  ready.value = false
  platform.value = requestedPlatform
  error.value = ''
  preview.value = null
  messagePreview.value = null
  recipientFile.value = false
  submitted.value = false
  busy.value = true
  if (!dialog.value.open) dialog.value.showModal()
  try {
    const [saved, prefs, snapshot, availableScripts] = await Promise.all([
      invoke(loadFields),
      invoke('load_launch_options'),
      row ? copyParameters(invoke, row) : null,
      invoke('list_warmup_scripts').catch(() => []),
    ])
    if (ticket !== opening) return
    const raw = snapshot && typeof snapshot === 'object' && !Array.isArray(snapshot)
      ? guarded ? {...row?.config,...snapshot} : snapshot : row?.config || {}
    const source = guarded && row ? {...saved,...raw} : {...saved}
    if (props.threadsMessages) {
      recipientFile.value=!row && saved.recipient_file===true
      if (Array.isArray(source.target_users)) source.target_users = source.target_users.join('\n')
      else if (row && !Object.hasOwn(raw,'target_users')) source.target_users = raw.target_user ?? raw.target_username ?? ''
      if (row && !Object.hasOwn(raw,'message_content')) source.message_content = raw.message_contents ?? ''
      else if (!Object.hasOwn(source,'message_content') && typeof source.message_contents === 'string') source.message_content = source.message_contents
    }
    Object.assign(fields, defaults, Object.fromEntries(Object.keys(defaults)
      .filter(key => Object.hasOwn(source,key) && (!guarded || typeof source[key]===typeof defaults[key]))
      .map(key => [key,source[key]])))
    if (!guarded && !hasText(fields.link_urls) && hasText(saved.link_url)) fields.link_urls = saved.link_url
    const savedPackage = guarded && row && !raw.expand_boost_comment_prefix && !raw.expand_threads_message_prefix
      ? raw.package || row.package : null
    fixedUsername.value = guarded && typeof raw.username === 'string' && raw.username.trim()
      ? raw.username.trim() : null
    const packages = (savedPackage ? [savedPackage] : raw.official_packages) ?? prefs.officialPackagesByPlatform?.[requestedPlatform] ?? [requestedPlatform === 'instagram' ? 'com.instagram.android' : 'com.instagram.barcelona']
    const hasHook = Object.hasOwn(raw, 'before_task_custom_script_id')
    Object.assign(launch, {
      savedPackages: prefs.officialPackagesByPlatform, savedPrefixes: prefs.clonePackagePrefixByPlatform,
      packages: Array.isArray(packages) ? packages.join(', ') : '',
      prefix: savedPackage || fixedUsername.value ? '' : raw.clone_package_prefix ?? prefs.clonePackagePrefixByPlatform?.[requestedPlatform] ?? '',
      rotate: raw.rotate_proxy ?? prefs.rotate_proxy ?? false,
      multi: fixedUsername.value ? false : raw.enable_multi_account ?? prefs.enable_multi_account ?? false,
      method: raw.switch_account_method ?? prefs.switch_account_method ?? 'profile',
      close: raw.close_app ?? prefs.close_app ?? true,
      min: raw.min_interval ?? prefs.task_interval?.[0] ?? 0,
      max: raw.max_interval ?? prefs.task_interval?.[1] ?? 0,
      hook: hasHook ? raw.before_task_custom_script_id : prefs.before_task_script_id,
      wait: hookWait(hasHook ? raw.before_task_wait_secs : prefs.before_task_wait_secs),
      keepGoing: hasHook ? raw.before_task_continue_on_error : prefs.before_task_continue_on_error,
    })
    scripts.value = availableScripts ?? []
    serials.value = [...new Set(selection.map(resolveSerial).filter(Boolean))]
    ready.value = true
  } catch (e) {
    if (ticket === opening) error.value = String(e)
  } finally {
    if (ticket === opening) busy.value = false
  }
}

async function importRecipients() {
  const ticket=opening
  try {
    const contents=await invoke('import_threads_message_targets')
    if (ticket===opening && dialog.value.open && typeof contents==='string') {
      fields.target_users=contents
      recipientFile.value=true
    }
  } catch (e) { if (ticket===opening && dialog.value.open) error.value=String(e) }
}

async function chooseFolder() {
  try { fields.avatars_path = await invoke('post_folder_pick') ?? null }
  catch (e) { error.value = String(e) }
}

function normalizeLinks(input) {
  return input.split(/\r?\n/).map(line => line.trim()).filter(Boolean).map(line => {
    try {
      const url = new URL(line)
      const authorityAndPath = line.split('://',2)[1]?.split(/[?#]/,1)[0] ?? ''
      const slash = authorityAndPath.indexOf('/')
      const rawPath = slash < 0 ? '/' : authorityAndPath.slice(slash)
      if (rawPath !== url.pathname || authorityAndPath.includes('\\')) return line
      if (url.username || url.password || url.port || !['http:', 'https:'].includes(url.protocol)) return line
      const refInQuery = [...url.searchParams.keys()].some(key => key.toLowerCase().includes('comment'))
      const refInHash = decodeURIComponent(url.hash).toLowerCase().includes('comment')
      return url.pathname.toLowerCase().includes('comment') || refInQuery || refInHash
        ? line : url.origin + url.pathname
    } catch { return line }
  }).join('\n')
}
function input() {
  const options = {
    selectedPlatform: platform.value, official_packages: [...new Set(launch.packages.split(',').map(p => p.trim()).filter(Boolean))],
    clone_package_prefix: launch.prefix, enable_multi_account: !!launch.multi, switch_account_method: launch.method,
    rotate_proxy: !!launch.rotate, close_app: !!launch.close, min_interval: Number(launch.min) || 0, max_interval: Number(launch.max) || 0,
  }
  const hook = Number(launch.hook)
  if (Number.isInteger(hook) && hook > 0) {
    options.before_task_custom_script_id = hook
    options.before_task_wait_secs = hookWait(launch.wait)
    options.before_task_continue_on_error = !!launch.keepGoing
  }
  const context = {
    platform:platform.value, serials:[...new Set(serials.value.map(s => String(s).trim()).filter(Boolean))],
    packages:options.official_packages, prefix:options.clone_package_prefix, multi:options.enable_multi_account,
    min_interval:options.min_interval, max_interval:options.max_interval,
  }
  return { context, options }
}

function sameMessagePlan(before, after) {
  if (!before || before.message !== after.message || JSON.stringify(before.targets) !== JSON.stringify(after.targets)) return false
  return after.targets.every(({serial}) => before.android_users[serial] === after.android_users[serial])
}

async function begin(submit) {
  if (!ready.value || busy.value || (guarded && submit && submitted.value)) return
  if (props.threadsMessages && (!fields.target_users.trim() || !fields.message_content.trim())) {
    error.value = 'Indicate the recipients and the text of the message'
    return
  }
  const shown = messagePreview.value
  if (props.threadsMessages && submit && !shown?.targets.length) return
  if (props.boostComments) {
    if (!fields.target_comment_urls.trim()) { error.value = 'Add at least one link'; return }
    if (!fields.enable_like_comment && !fields.enable_reply_comment) { error.value = 'Choose a like or an answer'; return }
    if (fields.enable_reply_comment && !fields.reply_contents.trim()) { error.value = 'Enter at least one answer option'; return }
    if (submit) fields.target_comment_urls = normalizeLinks(fields.target_comment_urls)
  }
  const captured = version, ticket = opening
  const live = () => ticket === opening && dialog.value.open
  const verify = () => {
    if (captured !== version) throw Error('The settings have changed. Check them out and run them again.')
  }
  const { context, options } = input()
  if (!context.serials.length) return
  busy.value = true
  error.value = ''
  try {
    if (submit) {
      await Promise.all([saveFields(),saveLaunch()])
      if (!live() || !await warnings.value.check(context, options) || !live()) return
    }
    verify()
    const request = {context,fixedUsername:fixedUsername.value}
    const settings = props.threadsMessages ? {...fields, recipient_file:recipientFile.value} : {...fields}
    const plan = props.threadsMessages ? await invoke('preview_threads_message', {...request,settings})
      : await invoke(props.boostComments ? 'preview_boost_comment_assignment'
        : instagram.value ? 'preview_instagram_profile_assignment' : 'preview_threads_profile_assignment', guarded ? request : {context})
    if (!live()) return
    verify()
    const targets = guarded ? plan.targets : plan
    preview.value = targets
    if (props.threadsMessages) messagePreview.value = plan
    if (guarded && plan.issues.unavailable_devices.length) {
      error.value = 'Unavailable: ' + plan.issues.unavailable_devices.map(id => taskDeviceLabel(props.phones,id)).join(', ')
      return
    }
    if (guarded && !submit && plan.issues.failure_reasons?.length) error.value = plan.issues.failure_reasons.join(' · ')
    if (!submit) return
    if (!targets.length) throw Error(plan.issues?.failure_reasons?.filter(Boolean).join(' · ') || 'The preview didn\'t find the right tasks.')
    if (props.threadsMessages && !sameMessagePlan(shown,plan))
      throw Error('The assignments have changed. Check the updated preview.')
    const delivery = {context, options, settings, fixedUsername:fixedUsername.value,
      expected:targets, expectedAndroidUsers:plan.android_users}
    const result = guarded ? await invoke(props.threadsMessages ? 'create_threads_message' : 'create_boost_comment_assignment', delivery)
      : await invoke(instagram.value ? 'create_instagram_profile_assignment' : 'create_threads_profile_assignment', {context, options})
    if (!live()) return
    const count = result.ids.length
    const missing = result.unavailable_devices.map(id => taskDeviceLabel(props.phones, id))
    const failed = result.failed_devices.map(id => taskDeviceLabel(props.phones, id))
    if (count) {
      if (guarded) submitted.value = true
      await emitEvent('reload_tasks', {})
      if (!live()) return
      emit('notice', 'Tasks are in place: ' + count)
      if (!missing.length && !failed.length) {
        dialog.value.close()
        return
      }
      const lines = ['Tasks are in place: ' + count]
      if (failed.length) lines.push('Mistake: ' + failed.join(', '))
      if (missing.length) lines.push('Unavailable: ' + missing.join(', '))
      error.value = lines.join(' · ')
    } else {
      error.value = result.failure_reasons?.filter(Boolean).join(' · ')
        || 'Tasks not created. Check devices, accounts, and settings.'
    }
  } catch (e) {
    if (!live()) return
    error.value = String(e)
    await emitEvent('NOTIFY', { type:'error', message:error.value, timeout:4000 })
  } finally { if (live()) busy.value = false }
}
function cancel() {
  if (!busy.value) dialog.value.close()
}
function closed() {
  if (dialog.value.open) return
  opening++
  busy.value = false
  if (ready.value && timer) saveFields().catch(e => emit('notice', String(e), 4000))
  if (launchTimer) saveLaunch().catch(e => emit('notice', String(e), 4000))
}
defineExpose({ open })
</script>

<template>
<dialog ref="dialog" :aria-labelledby="titleId" @cancel.prevent="cancel" @close="closed">
  <h2 :id="titleId">{{ threadsMessages ? 'Personal communications on the list ·' : boostComments ? 'Actions with selected comments ·' : 'Filling out a profile' }} {{ appName }}</h2>
  <p v-if="error" role="alert">{{ error }}</p>
  <template v-if="ready">
    <fieldset v-if="threadsMessages" :disabled="busy">
      <legend>Personal communications</legend>
      <label>Recipients <textarea v-model="fields.target_users" @input="recipientFile=false" placeholder="@username" rows="5"/></label>
      <p>Enter names by comma or from a new line.</p>
      <button type="button" @click="importRecipients">Import recipients from file</button>
      <p v-if="recipientFile">The list is downloaded from the file.</p>
      <label>Text of the communication <textarea v-model="fields.message_content" rows="5"/></label>
      <CommentCompose v-model="fields.message_content" field="dm_plain" platform="threads"/>
    </fieldset>
    <fieldset v-else-if="boostComments" :disabled="busy">
      <legend>Comments and action</legend>
      <label>References <textarea v-model="fields.target_comment_urls" rows="5"/></label>
      <p>One link to a line. The top comment is selected to link to a publication.</p>
      <label><input type="checkbox" v-model="fields.enable_like_comment"> Like it. Like it</label>
      <label><input type="checkbox" v-model="fields.enable_reply_comment"> Reply</label>
      <template v-if="fields.enable_reply_comment">
        <label>Options for response <textarea v-model="fields.reply_contents" rows="4"/></label>
        <CommentCompose v-model="fields.reply_contents" field="comment_lines" :platform="platform"/>
        <label>Order of response <select v-model="fields.reply_order"><option value="random">Random</option><option value="sequential">Consistent</option></select></label>
        <label><input type="checkbox" v-model="fields.insert_emoji"> Add an emoji</label>
      </template>
    </fieldset>
    <fieldset v-else :disabled="busy">
      <legend>Profile fields</legend>
      <p>Leave the field blank to keep the current value. Enter each option from a new line.</p>
      <label>Selection procedure <select v-model="fields.profile_order"><option value="random">Random</option><option value="sequential">Consistent</option></select></label>
      <label>Name <textarea v-model="fields.nicknames" rows="3"/></label>
      <CommentCompose v-model="fields.nicknames" field="nickname_lines" :platform="platform"/>
      <template v-if="instagram">
        <label>Username (@username) <textarea v-model="fields.usernames" rows="3"/></label>
        <CommentCompose v-model="fields.usernames" field="username_lines" :platform="platform"/>
      </template>
      <p v-else>Threads username is linked to Instagram. no change.</p>
      <label>Biography <textarea v-model="fields.bios" rows="3"/></label>
      <CommentCompose v-model="fields.bios" field="bio_lines" :platform="platform"/>
      <label>References <textarea v-model="fields.link_urls" rows="3"/></label>
      <label>Avatar folder <input v-model="fields.avatars_path"></label>
      <button @click="chooseFolder">Select a folder</button>
      <div v-if="instagram">
        <label for="profile-privacy">Account privacy</label>
        <select id="profile-privacy" v-model="fields.account_privacy">
          <option value="unchanged">No change</option>
          <option value="private">Closed account</option>
          <option value="public">Open account</option>
        </select>
      </div>
      <p role="status">{{ changes.length ? 'To be changed ' + changes.join(', ') : 'Nothing will change' }}</p>
    </fieldset>
    <fieldset :disabled="busy">
      <legend>Devices and launch</legend>
      <label v-for="phone in phones" :key="phone.serial">
        <input type="checkbox" v-model="serials" :value="phone.real_serial || phone.serial">
        {{ phone.model || taskDeviceLabel(phones,phone.real_serial || phone.serial) }}
      </label>
      <p v-if="!phones.length">No connected devices</p>
      <label>Packages {{ appName }} <input v-model="launch.packages"></label>
      <template v-if="fixedUsername">
        <p>Task account: @{{ fixedUsername.replace(/^@/, '') }}</p>
        <button type="button" @click="fixedUsername=null">Select an account again</button>
      </template>
      <template v-else>
        <label>Clone prefix <input v-model="launch.prefix"></label>
        <label><input type="checkbox" v-model="launch.multi"> Multiple accounts</label>
      </template>
      <label v-if="launch.multi">Switching accounts <select v-model="launch.method"><option value="profile">Through profile</option><option value="settings">Through settings</option></select></label>
      <label><input type="checkbox" v-model="launch.rotate"> Changing IP before the task</label>
      <label><input type="checkbox" v-model="launch.close"> Close app when the task ends</label>
      <label>Interval from, min <input type="number" min="0" v-model.number="launch.min"></label>
      <label>Interval before, min <input type="number" min="0" v-model.number="launch.max"></label>
      <label>Scenario before task <select v-model="launch.hook"><option :value="null">No script</option><option v-for="script in scripts" :key="script.id" :value="script.id">{{script.name}}</option></select></label>
      <template v-if="Number(launch.hook)>0">
        <label>Wait (s) <input type="number" min="0" max="600" v-model.number="launch.wait"></label>
        <label><input type="checkbox" v-model="launch.keepGoing"> Continue in case of error</label>
      </template>
    </fieldset>
    <section v-if="preview">
      <h3>Preview of tasks</h3>
      <template v-if="messagePreview">
        <p>Recipients: {{ messagePreview.recipients.length }}</p>
        <p v-if="messagePreview.duplicates">Repeats on the list: {{ messagePreview.duplicates }}</p>
        <p v-if="messagePreview.invalid.length">Misrepresented names: {{ messagePreview.invalid.join(', ') }}</p>
        <pre class="message-preview">{{ messagePreview.message }}</pre>
      </template>
      <p v-if="!preview.length">No suitable assignments</p>
      <ul v-else><li v-for="(target, i) in preview" :key="i"><template v-if="target.recipient">@{{ target.recipient }} · </template>{{ taskDeviceLabel(phones,target.serial) }} · {{ target.package || appName }} · {{ target.username || 'Current account' }}<template v-if="messagePreview?.android_users[target.serial] != null"> • Android profile {{ messagePreview.android_users[target.serial] }}</template><template v-if="target.due != null"> · {{ new Date(target.due * 1000).toLocaleTimeString('en-US', {hour:'2-digit', minute:'2-digit'}) }}</template></li></ul>
    </section>
    <button :disabled="busy || !serials.length" @click="begin(false)">Preview</button>
    <button :disabled="busy || !serials.length || (guarded && submitted) || (threadsMessages && !messagePreview?.targets.length)" @click="begin(true)">Run</button>
  </template>
  <button :disabled="busy" @click="dialog.close()">Close</button>
</dialog>
<TaskLaunchWarnings ref="warnings" :phones="phones" :version="() => version" @notice="error=$event" @devices="ids => { dialog.close(); emit('devices', ids) }"/>
</template>

<style scoped>
dialog { width: min(42rem, 95vw); max-height: 86vh; overflow: auto }
fieldset { margin-bottom: 1rem }
.message-preview { white-space: pre-wrap; overflow-wrap: anywhere }
label { display: block; margin: .5rem 0 }
textarea { display: block; width: 100%; box-sizing: border-box }
</style>
