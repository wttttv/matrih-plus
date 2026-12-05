<script setup>
import { reactive, ref } from 'vue'
const props = defineProps({ settings: Object })
const emit = defineEmits(['save'])
const dialog = ref(null)
const draft = reactive({})
const edited = new Set()
const fields = [
  ['screenResolutionSmall', 'Preview size, px', [240, 360, 480, 720]],
  ['screenResolutionBig', 'Large screen size, px', [360, 480, 720, 1080]],
  ['screenFpsSmall', 'Frequency of previews, personnel/s', [5, 10, 15, 20]],
  ['screenFpsBig', 'Large screen frequency, frames/s', [15, 24, 30, 60]],
]
function open() {
  edited.clear()
  Object.assign(draft, props.settings)
  if (localStorage.getItem('screenResolutionSmall') === null)
    draft.screenResolutionSmall = 480
  dialog.value.showModal()
}
function save() {
  emit(
    'save',
    Object.fromEntries(Array.from(edited, (key) => [key, draft[key]])),
  )
  dialog.value.close()
}
</script>
<template>
  <button @click="open">Display settings</button>
  <dialog ref="dialog">
    <form @submit.prevent="save">
      <h2>Display settings</h2>
      <label v-for="[key, title, options] in fields" :key="key"
        >{{ title }}
        <select v-model.number="draft[key]" @change="edited.add(key)">
          <option v-if="!options.includes(draft[key])" :value="draft[key]">
            {{ draft[key] }}
          </option>
          <option v-for="n in options" :key="n" :value="n">{{ n }}</option>
        </select></label
      >
      <div>
        <button type="button" @click="dialog.close()">Cancel</button
        ><button>Save</button>
      </div>
    </form>
  </dialog>
</template>
