<script setup>
import { computed, nextTick, onBeforeUnmount, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { taskScriptLabel, classifyFailure, helpFor, statusLabel } from './taskPresentation'

const modal = ref(null), output = ref(null), task = ref(null)
const text = ref(''), error = ref(''), loading = ref(false), expanded = ref(false)
const checked = ref([]), now = ref(Date.now()), copied = ref(false)
const steps = ['Check the connection of the device', 'Check the account', 'Check the parameters and materials of the task', 'Check the application screen']
const help = computed(() => helpFor(classifyFailure(task.value?.message)))
let cursor = 0, version = 0, clock, toastTimer
function stopClock() { clearInterval(clock) }
onBeforeUnmount(()=>{stopClock();clearTimeout(toastTimer)})
async function open(row, selfHelp = false) {
  version++
  stopClock()
  task.value = {...row}
  now.value = Date.now()
  if (Number(row.status) === 0) clock = setInterval(() => { now.value = Date.now() }, 1000)
  expanded.value = selfHelp
  checked.value = []
  copied.value = false
  loading.value = false
  cursor = 0
  text.value = error.value = ''
  if (!modal.value.open) modal.value.showModal()
  await refresh()
}
async function refresh() {
  if (loading.value || !task.value) return
  const request = version
  loading.value = true
  error.value = ''
  try {
    const [chunk, next] = await invoke('get_task_log', {taskId: task.value.id, sinceId: cursor,...(task.value.activityEvent==null?{}:{activityEvent:task.value.activityEvent})})
    if (version !== request || !chunk) return
    text.value += chunk
    cursor = next
    await nextTick()
    if (output.value) output.value.scrollTop = output.value.scrollHeight
  } catch (e) {
    if (request === version) error.value = String(e)
  } finally {
    if (request === version) loading.value = false
  }
}
async function copy() {
  try { await invoke('write_clipboard', {text:text.value}); copied.value=true;clearTimeout(toastTimer);toastTimer=setTimeout(()=>copied.value=false,2000) }
  catch (e) { console.error('Failed to copy the journal',e) }
}
defineExpose({open})
</script>
<template>
  <dialog ref="modal" class="task-log" @close="stopClock">
    <template v-if="task">
      <h2>Journal of Task #{{task.id}}</h2>
      <p>{{task.serial}} · {{taskScriptLabel(task)}} · {{statusLabel(task,now)}}</p>
      <template v-if="Number(task.status) === 3">
        <button :aria-expanded="expanded" @click="expanded=!expanded">Help with error</button>
        <section v-if="expanded">
          <p v-if="task.message">{{task.message}}</p>
          <strong>{{help.title}}</strong><p>{{help.meaning}}</p><p>{{help.action}}</p>
          <details><summary>Checklist</summary><label v-for="step in steps" :key="step"><input type="checkbox" :value="step" v-model="checked"> {{step}}</label></details>
          <p>Before repeating, check whether the post has appeared or sent a message. If the error occurs again, attach the task number, cause of failure, log and results of the checks to the request for support.</p>
        </section>
      </template>
      <p v-if="error" role="alert">Log loading error. {{error}}</p>
      <pre ref="output">{{loading ? 'Loading…' : text || (error ? '' : 'Journal is empty')}}</pre>
      <p v-if="copied" role="status">Copied</p><footer><button @click="refresh" :disabled="loading">Refresh</button>
        <button :disabled="!text" @click="copy">Copy the journal</button>
        <button @click="modal.close()">Close</button></footer>
    </template>
  </dialog>
</template>
<style scoped>
.task-log {width:min(52rem,90vw);max-height:85vh;overflow:auto}
.task-log pre {max-height:42vh;overflow:auto;white-space:pre-wrap;overflow-wrap:anywhere;user-select:text}
.task-log label {display:block}.task-log footer {display:flex;gap:.5rem}
</style>
