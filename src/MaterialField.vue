<script setup>
import { ref, nextTick, computed } from 'vue'
const props = defineProps(['item', 'field', 'label', 'groups', 'accounts'])
const emit = defineEmits(['save', 'advance'])
const editing = ref(false),
  draft = ref(''),
  input = ref(null)
const matches = computed(()=>[...new Set((props.accounts||[]).map(a=>a.replace(/^@+/,'')))].filter(a=>a.toLowerCase().includes(draft.value.trim().toLowerCase())).slice(0,8))
async function edit() {
  draft.value = String(props.item[props.field] ?? '')
  editing.value = true
  await nextTick()
  input.value?.focus()
  input.value?.select?.()
}
function finish(step = 0) {
  if (!editing.value) return
  editing.value = false
  if (String(props.item[props.field] ?? '') !== draft.value.trim())
    emit('save', draft.value.trim())
  if (step) emit('advance', step)
}
function key(e) {
  if (e.key === 'Escape') {
    editing.value = false
    e.preventDefault()
  }
  if (e.key === 'Enter' || e.key === 'Tab') {
    e.preventDefault()
    finish(e.shiftKey ? -1 : 1)
  }
}
defineExpose({ edit })
</script>
<template>
  <div class="material-field">
    <small>{{ label }}</small>
    <select
      v-if="editing && field === 'group_id'"
      v-model="draft"
      ref="input"
      :aria-label="label"
      @change="finish()"
      @keydown="key"
      @blur="finish()"
    >
      <option value="0">No group</option>
      <option v-for="g in groups" :key="g.id" :value="String(g.id)">
        {{ g.name }}
      </option>
    </select>
    <input
      v-else-if="editing"
      v-model="draft"
      ref="input"
      :aria-label="label"
      :type="field === 'no' ? 'number' : 'text'"
      :list="field === 'username' ? 'accounts-'+item.id : undefined"
      min="0"
      @keydown="key"
      @blur="finish()"
    />
    <button
      v-else
      class="field-value"
      :aria-label="label + ': ' + (item[field] || 'flat-out')"
      @click="edit"
    >
      {{
        field === 'group_id'
          ? groups.find((g) => g.id === item.group_id)?.name || 'No group'
          : field === 'username' && item.username
            ? '@' + item.username
            : item[field] || (field === 'no' ? 'Anybody' : '—')
      }}
    </button>
    <datalist v-if="editing && field==='username'" :id="'accounts-'+item.id"><option v-for="a in matches" :key="a" :value="a"/></datalist>
  </div>
</template>
