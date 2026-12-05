<script setup>
import { computed } from 'vue'
const props=defineProps({ daily:Array, now:Number })
defineEmits(['open'])
const labels={ posts:'Posts completed', browse_videos:'Views', likes:'Likes', follows: 'Follows' }
const format=new Intl.NumberFormat('ru',{notation:'compact',maximumFractionDigits:1})
function localDay(date){
  return [date.getFullYear(),String(date.getMonth()+1).padStart(2,'0'),String(date.getDate()).padStart(2,'0')].join('-')
}
const today=computed(()=>props.daily.find(row=>row.date===localDay(new Date(props.now))) || {})
const line=computed(()=>{
  const end=new Date(props.now), day=new Date(end.getFullYear(),end.getMonth(),end.getDate()-6)
  const byDay=new Map(props.daily.map(row=>[row.date,row.browse_videos]))
  const counts=Array.from({length:7},()=>{const value=byDay.get(localDay(day)) || 0;day.setDate(day.getDate()+1);return value})
  const max=Math.max(...counts)
  return max>0 ? counts.map((v,i)=>(i?'L':'M')+(i*50)+','+(44-v/max*40)).join(' ') : ''
})
</script>
<template><section class="task-overview output">
<h2>Activity today</h2><button @click="$emit('open')">View statistics</button>
<div class="numbers"><span v-for="(name,key) in labels" :key="key">{{ name }} · <b>{{ format.format(today[key] || 0) }}</b></span></div>
<svg v-if="line" viewBox="0 0 300 48" preserveAspectRatio="none" aria-label="Views in seven days" role="img"><path :d="line+' L300,48 L0,48 Z'" fill="currentColor" opacity=".1"/><path :d="line" fill="none" stroke="currentColor" stroke-width="2" vector-effect="non-scaling-stroke"/></svg><small>Views in 7 days</small>
</section></template>
<style scoped>.numbers{display:flex;flex-wrap:wrap;gap:16px}.output svg{display:block;width:100%;height:48px;color:#14695c}.output small{color:#53665f}</style>
