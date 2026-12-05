<script setup>
import { computed, onMounted, ref } from 'vue'
import { collect, history, historyError, outcomes, progress, refreshHistory, running, stop, stopping } from './profileCollection'
const props = defineProps({ accounts: Array, phones: Array, initial: Array })
const accounts = computed(() => props.accounts.filter(a => ['threads','instagram'].includes(a.platform)))
const chosen = ref([...(props.initial || [])])
const selected = computed(() => accounts.value.filter(a => chosen.value.includes(a.id)))
const instagramFields = [['posts','Publications'], ['followers','Followers'], ['following','Following']]
const fields = a => a.platform === 'threads' ? [instagramFields[1]] : instagramFields
const phone = id => props.phones.find(p => p.serial === id || p.real_serial === id)
const records = computed(() => {
  const groups = new Map()
  for (const row of history.value) {
    if (!groups.has(row.account)) groups.set(row.account, [])
    groups.get(row.account).push(row)
  }
  return groups
})
const date = t => new Date(t * 1000).toLocaleString('en-US')
function display(current, previous) {
  if (!current) return '—'
  if (current.exact == null) return '≈ ' + current.raw
  if (previous?.exact == null) return current.raw
  const delta = BigInt(current.exact) - BigInt(previous.exact)
  return current.raw + ' (' + (delta > 0 ? '+' : '') + delta.toLocaleString('en-US') + ')'
}
onMounted(refreshHistory)
</script>
<template>
  <section class="profile-stats">
    <h3>Instagram and Threads profile statistics</h3>
    <div class="controls">
      <button :disabled="running || !accounts.length" @click="chosen = accounts.map(a => a.id)">Select all profiles</button>
      <button :disabled="running || !selected.length" @click="collect([...selected], phone)">Collect from the phone ({{ selected.length }})</button>
      <button v-if="running" :disabled="stopping" @click="stop">Stop</button>
    </div>
    <p v-if="progress || historyError" role="status">{{ historyError || progress }}</p>
    <p v-if="!accounts.length">No Instagram or Threads accounts.</p>
    <article v-for="a in accounts" :key="a.id">
      <label><input type="checkbox" :disabled="running" :value="a.id" v-model="chosen"> {{ a.platform === 'threads' ? 'Threads' : 'Instagram' }} · @{{ a.username || '—' }}</label>
      <span>{{ phone(a.device)?.model }} {{ a.device || 'Phone\'s not assigned' }}</span>
      <strong v-if="outcomes[a.id]" role="status">{{ outcomes[a.id] }}</strong>
      <template v-if="records.get(a.id)?.length">
        <div>Last measurement {{ date(records.get(a.id)[0].time) }}</div>
        <div v-if="records.get(a.id)[0].home">{{ records.get(a.id)[0].home }}</div>
        <div v-if="records.get(a.id)[1]">Previous measurement {{ date(records.get(a.id)[1].time) }}</div>
        <div class="metrics"><span v-for="[k,label] in fields(a)" :key="k">{{ label }} · {{ display(records.get(a.id)[0].metrics[k], records.get(a.id)[1]?.metrics[k]) }}</span></div>
        <details><summary>History of measurements ({{ records.get(a.id).length }})</summary>
          <table><thead><tr><th>Date and time</th><th v-for="[k,label] in fields(a)" :key="k">{{ label }}</th></tr></thead>
            <tbody><tr v-for="(r,i) in records.get(a.id)" :key="i"><td>{{ date(r.time) }}<div v-if="r.home">{{ r.home }}</div></td><td v-for="[k] in fields(a)" :key="k">{{ display(r.metrics[k],records.get(a.id)[i+1]?.metrics[k]) }}</td></tr></tbody>
          </table>
        </details>
      </template>
    </article>
  </section>
</template>
<style scoped>
.profile-stats article {padding: .65rem 0; border-bottom: 1px solid #8885}
article > span, article > strong {margin-inline-start: .8rem}
.metrics {display:flex; flex-wrap:wrap; gap:1rem}
summary {cursor:pointer}
</style>
