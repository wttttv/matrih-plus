<script setup>
import { computed, reactive, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { emit as emitEvent } from '@tauri-apps/api/event'
import TaskLaunchWarnings from './TaskLaunchWarnings.vue'
import { copyParameters, creationSummary, hookWait, taskDeviceLabel } from './taskPresentation'

const props = defineProps({ phones: Array })
const emit = defineEmits(['notice', 'devices'])
const dialog = ref(null), warnings = ref(null)
const threshold = ref(0), serials = ref([]), scripts = ref([])
const options = reactive({})
const confirmed = ref(false), busy = ref(false), ready = ref(false), submitted = ref(false), error = ref('')
const preview = ref(null)
let generation = 0, version = 0, timer, previewTimer, saving = Promise.resolve()
const valid = computed(() => Number.isInteger(threshold.value) && threshold.value >= -2147483648 && threshold.value <= 2147483647)
const hookMissing = computed(() => options.hook > 0 && !scripts.value.some(script => script.id === options.hook))
function physical(value) {
  const serial = String(value ?? '').trim()
  return props.phones.find(phone => phone.serial === serial)?.real_serial || serial
}
const devices = computed(() => [...new Set([
  ...props.phones.filter(phone => phone.state === 'device' || !phone.state).map(phone => physical(phone.serial)),
  ...serials.value,
])].filter(Boolean))

function persistThreshold() {
  clearTimeout(timer)
  timer = null
  if (valid.value) {
    const maxViews = threshold.value
    saving = saving.catch(() => {}).then(() => invoke('save_delete_reel_settings', { maxViews }))
  }
  return saving
}
watch(threshold, () => {
  if (!ready.value) return
  clearTimeout(timer)
  timer = setTimeout(() => persistThreshold().catch(err => { error.value = String(err) }), 400)
}, { flush: 'sync' })
watch([threshold, serials, options], () => {
  version++
  confirmed.value = false
  preview.value = null
  schedulePreview()
}, { deep: true, flush: 'sync' })

async function open(selection = [], row = null) {
  if (busy.value && dialog.value.open) return
  const ticket = ++generation
  busy.value = true
  ready.value = false
  submitted.value = false
  confirmed.value = false
  preview.value = null
  error.value = ''
  if (!dialog.value.open) dialog.value.showModal()
  try {
    await (timer ? persistThreshold() : saving.catch(() => {}))
    const [maximum, prefs, available, snapshot] = await Promise.all([
      invoke('load_delete_reel_settings'), invoke('load_launch_options'),
      invoke('list_warmup_scripts').catch(() => []), row ? copyParameters(invoke, row) : null,
    ])
    if (ticket !== generation || !dialog.value.open) return
    const raw = snapshot || row?.config || {}
    const base = prefs || {}
    const savedPackages = base.officialPackagesByPlatform || {}
    const savedPrefixes = base.clonePackagePrefixByPlatform || {}
    const packages = raw.official_packages ?? savedPackages.instagram ?? ['com.instagram.android']
    const hasHook = Object.hasOwn(raw, 'before_task_custom_script_id')
    threshold.value = maximum ?? 0
    serials.value = [...new Set(selection.map(physical).filter(Boolean))]
    scripts.value = available || []
    Object.assign(options, {
      savedPackages, savedPrefixes, packages: Array.isArray(packages) ? packages.join(', ') : '',
      prefix: raw.clone_package_prefix ?? savedPrefixes.instagram ?? '',
      multi: raw.enable_multi_account ?? base.enable_multi_account ?? false,
      rotate: raw.rotate_proxy ?? base.rotate_proxy ?? false,
      close: raw.close_app ?? base.close_app ?? true,
      min: raw.min_interval ?? base.task_interval?.[0] ?? 0,
      max: raw.max_interval ?? base.task_interval?.[1] ?? 0,
      hook: Number(hasHook ? raw.before_task_custom_script_id : base.before_task_script_id) || null,
      wait: hookWait(hasHook ? raw.before_task_wait_secs : base.before_task_wait_secs),
      keepGoing: !!(hasHook ? raw.before_task_continue_on_error : base.before_task_continue_on_error),
    })
    ready.value = true
    schedulePreview()
  } catch (err) {
    if (ticket === generation) error.value = String(err)
  } finally {
    if (ticket === generation) busy.value = false
  }
}

function launchContext() {
  return {
    platform: 'instagram', serials: [...serials.value], multi: !!options.multi,
    packages: [...new Set(options.packages.split(',').map(value => value.trim()).filter(Boolean))],
    prefix: options.prefix.trim(),
    min_interval: Number(options.min) || 0, max_interval: Number(options.max) || 0,
  }
}

function schedulePreview() {
  clearTimeout(previewTimer)
  if (ready.value && dialog.value?.open && serials.value.length) {
    previewTimer = setTimeout(showPreview, 300)
  }
}

async function showPreview() {
  clearTimeout(previewTimer)
  if (busy.value || !ready.value || !serials.value.length) return
  confirmed.value = false
  busy.value = true
  error.value = ''
  const ticket = generation, revision = version
  try {
    const result = await invoke('preview_delete_reel_assignment', { context: launchContext() })
    if (ticket === generation && revision === version && dialog.value.open) preview.value = result
  } catch (err) {
    if (ticket === generation && dialog.value.open) error.value = String(err)
  } finally {
    if (ticket === generation) busy.value = false
  }
}

async function start() {
  if (busy.value || submitted.value || !ready.value || !confirmed.value || !valid.value || !preview.value?.targets.length) return
  if (Number(options.min) > Number(options.max)) {
    error.value = 'Check the task interval'
    return
  }
  busy.value = true
  error.value = ''
  const ticket = generation, revision = version
  const current = () => dialog.value?.open && ticket === generation
  const context = launchContext()
  const values = {
    max_views: threshold.value, close_app: !!options.close, rotate_proxy: !!options.rotate,
    before_task_custom_script_id: options.hook, before_task_wait_secs: hookWait(options.wait),
    before_task_continue_on_error: options.keepGoing,
  }
  try {
    await persistThreshold()
    await invoke('save_launch_options', { changes: {
      selectedPlatform: 'instagram', enable_multi_account: context.multi,
      officialPackagesByPlatform: { ...options.savedPackages, instagram: context.packages },
      clonePackagePrefixByPlatform: { ...options.savedPrefixes, instagram: context.prefix },
      task_interval: [context.min_interval, context.max_interval],
      close_app: values.close_app, rotate_proxy: values.rotate_proxy,
      before_task_script_id: values.before_task_custom_script_id,
      before_task_wait_secs: values.before_task_wait_secs,
      before_task_continue_on_error: values.before_task_continue_on_error,
    } })
    if (!current() || !(await warnings.value.check(context, values)) || !current()) return
    const previous = preview.value
    const fresh = await invoke('preview_delete_reel_assignment', { context })
    if (!current()) return
    if (revision !== version || !confirmed.value) throw Error('Settings have changed. Check them and confirm the deletion again.')
    preview.value = fresh
    if (fresh.issues.unavailable_devices.length || !fresh.targets.length)
      throw Error(creationSummary(fresh.issues, props.phones))
    if (previous && fresh.targets.some(target => !previous.targets.some(old =>
      old.serial===target.serial && old.package===target.package && old.username===target.username) ||
      previous.android_users?.[target.serial] !== fresh.android_users?.[target.serial]))
      throw Error('Change of assignment, check preview and confirm deletion again.')
    const result = await invoke('create_delete_reel_assignment', {
      context, options: values, expected: fresh.targets, expectedAndroidUsers: fresh.android_users || {},
    })
    if (!current()) return
    if (result.ids.length) {
      submitted.value = true
      await emitEvent('reload_tasks', {})
      if (!current()) return
      emit('notice', 'Tasks are in place: ' + result.ids.length)
      if (!result.failed_devices.length && !result.unavailable_devices.length) {
        dialog.value.close()
        return
      }
    }
    error.value = creationSummary(result, props.phones)
  } catch (err) {
    if (current()) error.value = err instanceof Error ? err.message : String(err)
  } finally {
    if (current()) {
      busy.value = false
      confirmed.value = false
    }
  }
}

function close() {
  if (busy.value) return
  if (timer) persistThreshold().catch(() => {})
  dialog.value.close()
}
function closed() {
  if (dialog.value.open) return
  clearTimeout(previewTimer)
  generation++
  busy.value = false
  ready.value = false
  confirmed.value = false
}
defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" aria-label="Delete Reels" @cancel.prevent="close" @close="closed">
    <form class="delete-reels" @submit.prevent="start">
      <h2>Delete Reels</h2>
      <p v-if="error" role="alert">{{ error }}</p>
      <template v-if="ready">
        <fieldset :disabled="busy">
          <legend>Devices</legend>
          <label v-for="serial in devices" :key="serial">
            <input v-model="serials" type="checkbox" :value="serial"> {{ taskDeviceLabel(phones, serial) }}
          </label>
          <p v-if="!devices.length">Connect the device via ADB.</p>
        </fieldset>
        <fieldset :disabled="busy">
          <legend>Launch settings</legend>
          <label>Maximum viewing <input v-model.number="threshold" type="number" step="1" required></label>
          <label>Application packages <input v-model="options.packages" placeholder="A comma"></label>
          <label>Clone prefix <input v-model="options.prefix"></label>
          <label><input v-model="options.multi" type="checkbox"> Multiple accounts</label>
          <div>
            <label>Minimum interval, min <input v-model.number="options.min" type="number" min="0" max="1440"></label>
            <label>Maximum interval, min <input v-model.number="options.max" type="number" min="0" max="1440"></label>
          </div>
          <label><input v-model="options.rotate" type="checkbox"> Changing IP before the task</label>
          <label><input v-model="options.close" type="checkbox"> Closing Instagram at the end</label>
          <label>Pre-task script
            <select v-model="options.hook">
              <option :value="null">No script</option>
              <option v-if="hookMissing" :value="options.hook">Script No{{ options.hook }} remotely</option>
              <option v-for="script in scripts" :key="script.id" :value="script.id">{{ script.name }}{{ script.enabled ? '' : ' (off)' }}</option>
            </select>
          </label>
          <template v-if="options.hook">
            <label>Waiting after the pre-scenario, c <input v-model.number="options.wait" type="number" min="0" max="600"></label>
            <label><input v-model="options.keepGoing" type="checkbox"> Continue with a prescient error</label>
          </template>
        </fieldset>
        <p v-if="valid && threshold < 0">With a negative threshold, rollers are not removed.</p>
        <label v-else-if="valid"><input v-model="confirmed" type="checkbox" :disabled="busy || !preview?.targets.length">
          Confirm the removal of Reels with {{ threshold }} viewing or less
          {{ options.multi ? 'in designated accounts' : 'on-going accounts' }} on selected devices.
        </label>
        <label v-if="valid && threshold < 0"><input v-model="confirmed" type="checkbox" :disabled="busy || !preview?.targets.length"> Confirming the threshold.</label>
        <div v-if="preview" class="reel-preview" aria-live="polite">
          <strong>Appointments: {{ preview.targets.length }}</strong>
          <ul v-if="preview.targets.length">
            <li v-for="target in preview.targets" :key="JSON.stringify(target)">
              {{ taskDeviceLabel(phones,target.serial) }} · {{ target.username || 'Current account' }} ·
              {{ target.package || (options.prefix.trim() ? 'Clones by prefix' : 'com.instagram.android') }}
              <span v-if="preview.android_users?.[target.serial]"> · Android profile {{ preview.android_users[target.serial] }}</span>
            </li>
          </ul>
          <p v-for="(issue,index) in preview.issues.errors" :key="index">{{ issue }}</p>
        </div>
      </template>
      <div>
        <button type="button" :disabled="busy" @click="close">Close</button>
        <button v-if="ready" type="button" :disabled="busy || !serials.length" @click="showPreview">Preview</button>
        <button type="submit" :disabled="busy || submitted || !ready || !confirmed || !valid || !preview?.targets.length">Run</button>
      </div>
    </form>
  </dialog>
  <TaskLaunchWarnings ref="warnings" :phones="phones" :version="()=>version"
    @notice="emit('notice',$event)" @devices="dialog.close();emit('devices',$event)" />
</template>

<style scoped>
.delete-reels { min-width: min(34rem, 80vw); }
fieldset { display: grid; gap: .4rem; }
fieldset > div { display: flex; gap: .75rem; flex-wrap: wrap; }
fieldset input[type="number"] { width: 7rem; }
.delete-reels > .reel-preview { display: block; }
</style>
