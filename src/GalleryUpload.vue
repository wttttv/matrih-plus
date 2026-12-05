<script setup>
import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
const props = defineProps(['phones', 'active', 'selected'])
const online = computed(() => props.phones.filter((p) => p.state === 'device'))
const dialog = ref(null),
  destinations = ref([]),
  busy = ref(false),
  results = ref([]),
  error = ref(''),
  progress = ref('')
function open() {
  const phone =
    props.active || online.value.find((p) => p.real_serial === props.selected)
  destinations.value = phone ? [phone.serial] : []
  results.value = []
  error.value = ''
  progress.value = ''
  dialog.value.showModal()
}
async function upload() {
  if (busy.value || !destinations.value.length) return
  busy.value = true
  error.value = ''
  results.value = []
  try {
    const paths = await invoke('material_pick', { gallery: true })
    if (!paths.length) {
      error.value = 'Files not selected'
      return
    }
    for (const serial of destinations.value) {
      for (const path of paths) {
        const name = path.split('/').pop()
        progress.value = serial + ' · ' + name
        try {
          await invoke('gallery_push', { serial, path })
          results.value.push({ serial, name, ok: true })
        } catch (e) {
          results.value.push({ serial, name, ok: false, error: String(e) })
        }
      }
    }
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
    progress.value = ''
  }
}
</script>
<template>
  <button @click="open">Upload to gallery</button>
  <dialog ref="dialog" @cancel="(e) => busy && e.preventDefault()">
    <h2>Upload to gallery</h2>
    <p v-if="!online.length">No phones connected</p>
    <label v-for="p in online" :key="p.serial"
      ><input
        type="checkbox"
        v-model="destinations"
        :value="p.serial"
        :disabled="busy"
      />
      {{ p.model }} · {{ p.serial }}</label
    >
    <p v-if="progress" role="status">{{ progress }}</p>
    <ul v-if="results.length">
      <li v-for="(r, i) in results" :key="i">
        {{ r.name }} · {{ r.serial }} · {{ r.ok ? 'Loaded' : r.error }}
      </li>
    </ul>
    <p v-if="error" role="alert">{{ error }}</p>
    <footer>
      <button @click="dialog.close()" :disabled="busy">Close</button
      ><button @click="upload" :disabled="busy || !destinations.length">
        Choose files
      </button>
    </footer>
  </dialog>
</template>
<style scoped>
label {
  display: block;
  margin: 0.8rem 0;
}
footer {
  display: flex;
  justify-content: flex-end;
  gap: 0.5rem;
  margin-top: 1rem;
}
dialog {
  max-height: 80vh;
  overflow: auto;
}
</style>
