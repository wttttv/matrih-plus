<script setup>
import { computed, onActivated, onMounted, onBeforeUnmount, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { targetApp } from './warmupPlatforms'
import StatisticsTrend from './StatisticsTrend.vue'

const emit = defineEmits(['notice'])
const ranges = { today: 'Today', '7d': '7 days', '30d': '30 days', all: 'All the time' }
const metrics = {
  posts: ['Completed Post tasks', '#225bb4'],
  browse_videos: ['Views', '#14695c'],
  likes: ['Likes', '#b13e64'],
  warmup_seconds: ['Duration of viewing', '#3766a5'],
  follows: ['Following', '#347b33'],
  comments: ['Comments', '#8b6028'],
  favorites: ['Conservation', '#954091'],
}
const range = ref('7d'), platform = ref(''), metric = ref('browse_videos')
const totals = ref({}), daily = ref([]), loaded = ref(false), loading = ref(false)
const counters = ref({})
let request = 0, animation
const multiPlatform = targetApp() === 'all'

function dateKey(date) {
  return [date.getFullYear(), String(date.getMonth()+1).padStart(2,'0'), String(date.getDate()).padStart(2,'0')].join('-')
}
const points = computed(() => {
  const end = new Date()
  let first = new Date(end.getFullYear(), end.getMonth(), end.getDate())
  if (range.value === 'all') {
    if (!daily.value.length) return []
    const [year, month, day] = daily.value[0].date.split('-').map(Number)
    first = new Date(year, month-1, day)
  } else {
    first.setDate(first.getDate() - ({ today:0, '7d':6, '30d':29 }[range.value]))
  }
  const values = new Map(daily.value.map(row => [row.date, row[metric.value]]))
  const data = []
  for (let day = first; day <= end; day.setDate(day.getDate()+1)) {
    const key = dateKey(day)
    data.push({ date:key, value:values.get(key) ?? 0 })
  }
  return data
})
function duration(n) {
  if (!(n > 0)) return '0m'
  const h = Math.floor(n/3600), m = Math.floor(n%3600/60)
  return h ? h+'h '+m+'m' : m ? m+'m' : Math.floor(n)+'s'
}
function animate(values) {
  cancelAnimationFrame(animation)
  const from = { ...counters.value }, start = performance.now()
  function frame(now) {
    const progress = Math.min(1,(now-start)/1000)
    const factor = progress === 1 ? 1 : 1-Math.pow(2,-10*progress)
    for (const key of Object.keys(values)) counters.value[key] = Math.round((from[key] || 0) + (values[key]-(from[key] || 0))*factor)
    if (progress < 1) animation = requestAnimationFrame(frame)
  }
  animation = requestAnimationFrame(frame)
}
async function refresh() {
  const seq = ++request
  loading.value = true
  try {
    const result = await invoke('get_dashboard_stats',{ range:range.value, platform:platform.value || null })
    if (seq !== request) return
    totals.value = result.totals
    daily.value = result.daily
    animate(result.totals)
  } catch (e) {
    if (seq === request) emit('notice', String(e), 3000)
  } finally {
    if (seq === request) { loading.value = false; loaded.value = true }
  }
}
watch([range,platform], refresh)
onMounted(refresh)
let firstActivation = true
onActivated(() => {
  if (firstActivation) firstActivation = false
  else refresh()
})
onBeforeUnmount(() => { ++request; cancelAnimationFrame(animation) })
</script>
<template>
<section class="statistics">
  <header><h2>Statistics</h2><button :disabled="loading" @click="refresh">Refresh</button></header>
  <div class="stats-controls">
    <div role="group" aria-label="Period"><button v-for="(label,key) in ranges" :key="key" :aria-pressed="range===key" @click="range=key">{{ label }}</button></div>
    <select v-if="multiPlatform" v-model="platform" aria-label="Platform for statistics"><option value="">All platforms</option><option value="instagram">Instagram</option><option value="threads">Threads</option></select>
  </div>
  <template v-if="loaded">
    <dl class="stats-cards"><div v-for="([label,color],key) in metrics" :key="key">
      <dt>{{ label }}</dt><dd :style="{color}">{{ key==='warmup_seconds' ? duration(totals[key]) : (counters[key] || 0).toLocaleString('en-US') }}</dd>
    </div></dl>
    <section class="trend" :aria-busy="loading">
      <h3>Dynamics by day</h3>
      <div role="group" aria-label="Schedule indicator"><button v-for="([label],key) in metrics" :key="key" :aria-pressed="metric===key" @click="metric=key">{{ label }}</button></div>
      <StatisticsTrend :points="points" :label="metrics[metric][0]" :color="metrics[metric][1]" :format="metric==='warmup_seconds' ? duration : n=>n.toLocaleString('en-US')"/>
    </section>
  </template>
  <p v-else>Loading statistics…</p>
</section>
</template>
<style scoped>
.statistics {padding:20px}.statistics header,.stats-controls,.statistics [role=group]{display:flex;gap:8px;align-items:center;flex-wrap:wrap}.statistics header,.stats-controls{justify-content:space-between;margin-bottom:16px}.statistics h2,.statistics h3{margin:0}.statistics button[aria-pressed=true]{background:#174b40;color:white}.stats-cards{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:10px}.stats-cards>div,.trend{background:#fff;border:1px solid #d2ddd8;border-radius:10px;padding:16px}.stats-cards dt{font-size:14px}.stats-cards dd{margin:8px 0 0;font-size:26px;font-variant-numeric:tabular-nums}.trend h3{margin-bottom:12px}.trend[aria-busy=true] svg{opacity:.55}
</style>
