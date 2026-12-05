<script setup>
import { computed, onMounted, onUnmounted, reactive, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { emit as emitEvent, listen } from '@tauri-apps/api/event'
import TaskLaunchWarnings from './TaskLaunchWarnings.vue'
import { copyParameters, creationSummary, hookWait, taskDeviceLabel } from './taskPresentation'

const props = defineProps({ active: Boolean, phones: Array, selection: Array, platforms: Array })
const emit = defineEmits(['notice', 'devices'])
const names = { generic: 'Anybody', instagram: 'Instagram', threads: 'Threads' }
const official = { instagram: 'com.instagram.android', threads: 'com.instagram.barcelona' }
const defaults = () => ({ id: null, name: '', description: '', platform: 'generic', command: '',
  working_dir: '', env_json: '', timeout_secs: 1800, enabled: true })

const scripts = ref([]), draft = ref(defaults()), loadError = ref('')
const editor = ref(null), removeDialog = ref(null), runDialog = ref(null), warnings = ref(null)
const removing = ref(null), editBusy = ref(false), editError = ref('')
const running = ref(null), serials = ref([]), options = reactive({}), runError = ref(''), runResult = ref(null)
const runBusy = ref(false), ready = ref(false)
let catalogueVersion = 0, generation = 0, version = 0, live = true, unsubscribe
const generic = computed(() => running.value?.platform === 'generic')
const available = computed(() => (props.phones || []).filter(phone => phone.state === 'device' || !phone.state))
const missingHook = computed(() => {
  const id = Number(options.hook)
  return id > 0 && !scripts.value.some(script => script.id === id) ? id : null
})

function physical(serial) {
  const value = String(serial ?? '').trim()
  return (props.phones || []).find(phone => phone.serial === value)?.real_serial || value
}
function selected(values) { return [...new Set((values || []).map(physical).filter(Boolean))] }
const devices = computed(() => {
  const physicalIds = selected(available.value.map(phone => phone.real_serial || phone.serial))
  return [...new Set([...physicalIds, ...serials.value])].map(id => ({
    id, label: taskDeviceLabel(props.phones, id), online: physicalIds.includes(id)
  }))
})

async function reload() {
  const read = ++catalogueVersion
  try {
    const result = await invoke('list_warmup_scripts')
    if (live && read === catalogueVersion) { scripts.value = result || []; loadError.value = '' }
    return result || []
  } catch (error) {
    if (live && read === catalogueVersion) loadError.value = String(error)
    throw error
  }
}

function edit(script) {
  draft.value = script ? { ...defaults(), ...script } : defaults()
  editError.value = ''
  editor.value.showModal()
}

async function save() {
  if (editBusy.value) return
  editBusy.value = true
  editError.value = ''
  try {
    const script = { ...draft.value, timeout_secs: Number(draft.value.timeout_secs) || 1800 }
    await invoke('save_warmup_script', { script })
    editor.value.close()
    await reload()
  } catch (error) { editError.value = String(error) }
  finally { editBusy.value = false }
}

function askRemove(script) {
  removing.value = script
  editError.value = ''
  removeDialog.value.showModal()
}

async function remove() {
  if (editBusy.value || !removing.value) return
  editBusy.value = true
  editError.value = ''
  try {
    await invoke('delete_custom_script', { id: removing.value.id })
    removeDialog.value.close()
    await reload()
  } catch (error) { editError.value = String(error) }
  finally { editBusy.value = false }
}

function list(packages) {
  return [...new Set(String(packages ?? '').split(',').map(item => item.trim()).filter(Boolean))]
}
function setPackages() {
  options.packages = (options.savedPackages?.[options.platform] ?? [official[options.platform]]).join(', ')
  options.prefix = options.savedPrefixes?.[options.platform] ?? ''
}

async function openRun(script, serialSelection = props.selection, row = null) {
  if (runBusy.value && runDialog.value.open) return
  const ticket = ++generation
  if (!runDialog.value.open) runDialog.value.showModal()
  ready.value = false
  runBusy.value = true
  runError.value = ''
  runResult.value = null
  running.value = script || null
  const current = () => live && runDialog.value?.open && generation === ticket
  try {
    const [prefs, rows, snapshot] = await Promise.all([
      invoke('load_launch_options'),
      row ? reload() : scripts.value,
      row ? copyParameters(invoke, row) : {}
    ])
    if (!current()) return
    const raw = snapshot && typeof snapshot === 'object' ? snapshot : {}
    const id = script?.id ?? raw.custom_script_id ?? row?.config?.custom_script_id
    const entry = rows.find(item => item.id === Number(id)) || script
    if (!entry?.enabled) throw Error('The saved script is unavailable.')
    const allowed = props.platforms || []
    const chosen = raw.selectedPlatform ?? row?.platform ?? prefs?.selectedPlatform
    const platform = entry.platform === 'generic' ? (allowed.includes(chosen) ? chosen : allowed[0]) : entry.platform
    if (!allowed.includes(platform)) throw Error('Script platform unavailable.')
    running.value = entry
    serials.value = selected(serialSelection)
    const savedPackages = prefs?.officialPackagesByPlatform || {}
    const savedPrefixes = prefs?.clonePackagePrefixByPlatform || {}
    const packages = raw.official_packages ?? savedPackages[platform] ?? [official[platform]]
    const hasHook = Object.hasOwn(raw, 'before_task_custom_script_id')
    Object.assign(options, { platform, savedPackages, savedPrefixes,
      packages: Array.isArray(packages) ? packages.join(', ') : '',
      prefix: raw.clone_package_prefix ?? savedPrefixes[platform] ?? '',
      multi: entry.platform !== 'generic' && (raw.enable_multi_account ?? prefs?.enable_multi_account ?? false),
      method: raw.switch_account_method ?? prefs?.switch_account_method ?? 'profile',
      close: raw.close_app ?? prefs?.close_app ?? true,
      rotate: raw.rotate_proxy ?? prefs?.rotate_proxy ?? false,
      min: raw.min_interval ?? prefs?.task_interval?.[0] ?? 0,
      max: raw.max_interval ?? prefs?.task_interval?.[1] ?? 0,
      hook: hasHook ? raw.before_task_custom_script_id : prefs?.before_task_script_id ?? null,
      wait: hookWait(hasHook ? raw.before_task_wait_secs : prefs?.before_task_wait_secs),
      keepGoing: hasHook ? raw.before_task_continue_on_error : prefs?.before_task_continue_on_error,
    })
    ready.value = true
  } catch (error) { if (current()) runError.value = String(error) }
  finally { if (current()) runBusy.value = false }
}

function runInput() {
  const packages = list(options.packages), multi = !generic.value && !!options.multi
  const values = { custom_script_id: running.value.id, custom_script_platform: running.value.platform,
    selectedPlatform: options.platform, enable_multi_account: multi, official_packages: packages,
    clone_package_prefix: options.prefix, min_interval: Number(options.min) || 0, max_interval: Number(options.max) || 0,
    switch_account_method: options.method, close_app: !!options.close, rotate_proxy: !!options.rotate }
  const hook = Number(options.hook)
  if (Number.isSafeInteger(hook) && hook > 0) {
    values.before_task_custom_script_id = hook
    values.before_task_wait_secs = hookWait(options.wait)
    values.before_task_continue_on_error = !!options.keepGoing
  }
  return { context: { platform: options.platform, serials: selected(serials.value), packages, multi,
    prefix: options.prefix, min_interval: values.min_interval, max_interval: values.max_interval }, values }
}

function saveLaunch(values) {
  return invoke('save_launch_options', { changes: {
    selectedPlatform: values.selectedPlatform,
    ...(!generic.value ? {enable_multi_account: values.enable_multi_account,
      switch_account_method: values.switch_account_method} : {}),
    officialPackagesByPlatform: { ...options.savedPackages, [options.platform]: values.official_packages },
    clonePackagePrefixByPlatform: { ...options.savedPrefixes, [options.platform]: values.clone_package_prefix },
    task_interval: [values.min_interval, values.max_interval], close_app: values.close_app,
    rotate_proxy: values.rotate_proxy, before_task_script_id: values.before_task_custom_script_id ?? null,
    before_task_wait_secs: values.before_task_wait_secs ?? 0, before_task_continue_on_error: values.before_task_continue_on_error ?? false
  } })
}

async function start() {
  if (!ready.value || runBusy.value || !serials.value.length) return
  const ticket = generation, submitted = version
  const current = () => live && runDialog.value?.open && ticket === generation
  runBusy.value = true
  runError.value = ''
  runResult.value = null
  try {
    const { context, values } = runInput()
    const online = selected(available.value.map(phone => phone.real_serial || phone.serial))
    const gone = context.serials.filter(id => !online.includes(id))
    if (gone.length) throw Error('Selected devices are not available: ' + gone.map(id => taskDeviceLabel(props.phones,id)).join(', '))
    await saveLaunch(values)
    if (!current() || !(await warnings.value.check(context, values)) || !current()) return
    if (submitted !== version) throw Error('Settings changed during the check. Check them out and run them again.')
    const result = await invoke('create_custom_script_assignment', { context, options: values })
    if (!current()) return
    if (result.ids.length) {
      await emitEvent('reload_tasks', {})
      if (!current()) return
      emit('notice', 'Tasks are in place: ' + result.ids.length)
      if (!result.failed_devices.length && !result.unavailable_devices.length) {
        runDialog.value.close()
        return
      }
      runResult.value = result
    } else {
      throw Error(creationSummary(result,props.phones))
    }
  } catch (error) {
    if (current()) {
      runError.value = error instanceof Error ? error.message : String(error)
      await emitEvent('NOTIFY', { type: 'error', message: runError.value, timeout: 4000 })
    }
  } finally { if (current()) runBusy.value = false }
}

function closeRun() {
  if (!runBusy.value) runDialog.value.close()
}
function closedRun() {
  if (runDialog.value.open) return
  generation++
  runBusy.value = false
  ready.value = false
}
function openCopy(row) { return openRun(null, [row.serial], row) }
function openById(id) {
  const script = scripts.value.find(item => item.id === id)
  if (script?.enabled) return openRun(script)
}
watch([options, serials], () => { version++; runResult.value = null }, { deep: true, flush: 'sync' })
watch(() => props.active, active => { if (active) reload().catch(() => {}) })
onMounted(async () => {
  const off = await listen('custom_scripts_updated', () => reload().catch(() => {}))
  if (live) { unsubscribe = off; await reload().catch(() => {}) }
  else off()
})
onUnmounted(() => { live = false; unsubscribe?.() })
defineExpose({ scripts, openById, openCopy })
</script>

<template>
  <section v-if="active" class="custom-scripts" aria-label="Custom scripts">
    <div class="script-actions"><h1>Custom scripts</h1><button @click="edit(null)">New scenario</button></div>
    <p v-if="loadError" role="alert">{{ loadError }}</p>
    <p v-else-if="!scripts.length">No scripts saved.</p>
    <article v-for="script in scripts" :key="script.id" class="script-card">
      <div>
        <h2>{{ script.name }}</h2>
        <p>{{ names[script.platform] || script.platform }}<span v-if="!script.enabled"> • off</span></p>
        <p v-if="script.description">{{ script.description }}</p>
      </div>
      <div class="script-actions">
        <button :disabled="!script.enabled" @click="openRun(script)">Run</button>
        <button @click="edit(script)">Change</button>
        <button @click="askRemove(script)">Delete…</button>
      </div>
    </article>
  </section>

  <dialog ref="editor" aria-label="Scenario settings" @cancel.prevent="!editBusy && editor.close()">
    <form class="script-form" @submit.prevent="save">
      <h2>{{ draft.id ? 'Scenario settings' : 'New scenario' }}</h2>
      <p v-if="editError" role="alert">{{ editError }}</p>
      <fieldset :disabled="editBusy">
        <label>Title: <input v-model="draft.name" required></label>
        <label>Description <textarea v-model="draft.description" rows="2"></textarea></label>
        <label>Platform <select v-model="draft.platform">
          <option value="generic">Anybody</option>
          <option v-for="platform in platforms" :key="platform" :value="platform">{{ names[platform] }}</option>
        </select></label>
        <label>Team on Mac <input v-model="draft.command" required></label>
        <label>Work folder <input v-model="draft.working_dir"></label>
        <label>Environmental Variables (JSON) <textarea v-model="draft.env_json" rows="3"></textarea></label>
        <label>Time out, with <input v-model.number="draft.timeout_secs" type="number" min="1"></label>
        <label><input v-model="draft.enabled" type="checkbox"> Script included</label>
      </fieldset>
      <div class="script-actions"><button type="button" :disabled="editBusy" @click="editor.close()">Cancel</button>
        <button type="submit" :disabled="editBusy || !draft.name.trim() || !draft.command.trim()">Save</button></div>
    </form>
  </dialog>

  <dialog ref="removeDialog" aria-label="Delete the script" @cancel.prevent="!editBusy && removeDialog.close()">
    <h2>Delete the{{ removing?.name }}»?</h2>
    <p v-if="editError" role="alert">{{ editError }}</p>
    <div class="script-actions"><button :disabled="editBusy" @click="removeDialog.close()">Cancel</button>
      <button :disabled="editBusy" @click="remove">Delete</button></div>
  </dialog>

  <dialog ref="runDialog" aria-label="Launching a user script" @cancel.prevent="closeRun" @close="closedRun">
    <form class="script-form" @submit.prevent="start">
      <h2>Launch {{ running?.name }}</h2>
      <p v-if="runError" role="alert">{{ runError }}</p>
      <div v-if="runResult" role="status">
        <h3>Not all tasks are done</h3>
        <p>Tasks are in place: {{ runResult.ids.length }}</p>
        <p v-if="runResult.failed_devices.length">Mistake: {{ runResult.failed_devices.map(id=>taskDeviceLabel(phones,id)).join(', ') }}</p>
        <p v-for="(reason, index) in runResult.failure_reasons" :key="index">{{ reason }}</p>
        <p v-if="runResult.unavailable_devices.length">Unavailable: {{ runResult.unavailable_devices.map(id=>taskDeviceLabel(phones,id)).join(', ') }}</p>
      </div>
      <template v-if="ready">
        <fieldset :disabled="runBusy">
          <legend>Devices</legend>
          <label v-for="device in devices" :key="device.id"><input v-model="serials" type="checkbox" :value="device.id">
            {{ device.label }}<span v-if="!device.online"> • unavailable</span></label>
          <p v-if="!devices.length">Connect the device to start the script.</p>
        </fieldset>
        <fieldset :disabled="runBusy">
          <legend>Launch settings</legend>
          <label v-if="generic">Device platform <select v-model="options.platform" @change="setPackages">
            <option v-for="platform in platforms" :key="platform" :value="platform">{{ names[platform] }}</option>
          </select></label>
          <p v-else>{{ names[options.platform] }}</p>
          <label>Application packages <input v-model="options.packages" placeholder="A comma"></label>
          <label>Clone packet prefix <input v-model="options.prefix"></label>
          <label v-if="!generic"><input v-model="options.multi" type="checkbox"> Multiple accounts</label>
          <label v-if="!generic && options.multi">Switching accounts through <select v-model="options.method">
            <option value="profile">Profile</option><option value="settings">Settings</option>
          </select></label>
          <div class="script-actions">
            <label>Minimum interval, min <input v-model.number="options.min" type="number" min="0" max="1440"></label>
            <label>Maximum interval, min <input v-model.number="options.max" type="number" min="0" max="1440"></label>
          </div>
          <label><input v-model="options.rotate" type="checkbox"> Changing IP before the task</label>
          <label><input v-model="options.close" type="checkbox"> Close the annex at completion</label>
          <label>Pre-task script <select v-model="options.hook"><option :value="null">No script</option>
            <option v-if="missingHook" :value="missingHook">Script No{{ missingHook }} remotely</option>
            <option v-for="script in scripts" :key="script.id" :value="script.id">
              {{ script.name }}{{ script.enabled ? '' : ' (off)' }}
            </option>
          </select></label>
          <template v-if="options.hook">
            <label>Waiting after the pre-scenario, c <input v-model.number="options.wait" type="number" min="0" max="600"></label>
            <label><input v-model="options.keepGoing" type="checkbox"> Continue with a prescient error</label>
          </template>
        </fieldset>
      </template>
      <div class="script-actions"><button type="button" :disabled="runBusy" @click="closeRun">Close</button>
        <button type="submit" :disabled="!ready || runBusy || !serials.length">Run</button></div>
    </form>
  </dialog>
  <TaskLaunchWarnings ref="warnings" :phones="phones" :version="()=>version" @notice="emit('notice',$event)"
    @devices="ids=>{runDialog.close();emit('devices',ids)}"/>
</template>

<style scoped>
.custom-scripts { display:grid;gap:.8rem;padding:1rem 0; }
.script-actions { display:flex;align-items:center;gap:.65rem;flex-wrap:wrap; }
.custom-scripts > .script-actions h1 { margin:0;flex:1; }
.script-card { display:flex;justify-content:space-between;align-items:center;gap:.8rem;flex-wrap:wrap;padding:.8rem;border:1px solid var(--border,#555);border-radius:.6rem; }
.script-card h2,.script-card p { margin:.25rem 0; }
.script-form { width:min(38rem,80vw); }
.script-form fieldset { display:grid;gap:.55rem;margin:.65rem 0;padding:.65rem; }
.script-form label { display:grid;gap:.2rem; }
.script-form label:has(input[type=checkbox]) { display:flex;align-items:center; }
.script-form textarea { resize:vertical; }
</style>
