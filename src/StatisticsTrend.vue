<script setup>
import { computed, onMounted, onBeforeUnmount, ref, watch } from 'vue'

const props = defineProps({ points:Array, color:String, label:String, format:Function })
const wrap = ref(null), width = ref(640), height = ref(224), hover = ref(-1)
let observer
onMounted(() => {
  observer = new ResizeObserver(([entry]) => {
    width.value = Math.max(200,entry.contentRect.width)
    height.value = Math.max(120,entry.contentRect.height)
  })
  observer.observe(wrap.value)
})
onBeforeUnmount(() => observer?.disconnect())
watch(() => props.points, () => { hover.value = -1 })
const max = computed(() => props.points.reduce((n,p)=>Math.max(n,p.value),1))
const step = computed(() => {
  const rough = max.value/4, power = 10**Math.floor(Math.log10(rough))
  const unit = [1,2,5,10].find(n=>rough/power<=n) || 10
  return Math.max(1,unit*power)
})
const top = computed(()=>Math.ceil(max.value/step.value)*step.value)
const ticks = computed(()=>Array.from({length:Math.round(top.value/step.value)+1},(_,i)=>i*step.value))
const span = computed(()=>Math.max(1,width.value-60))
function x(i) { return 44+span.value*(props.points.length===1 ? .5 : i/(props.points.length-1)) }
function y(value) { return 12+Math.max(1,height.value-34)*(1-value/top.value) }
const line = computed(()=>props.points.map((p,i)=>(i?'L':'M')+x(i)+' '+y(p.value)).join(' '))
const labels = computed(()=>{
  const count = props.points.length, step = Math.ceil(count/7), result=[]
  for(let i=0;i<count;i+=step) result.push(i)
  if(count && result.at(-1)!==count-1) {
    if(count-1-result.at(-1)<step*.6) result.pop()
    result.push(count-1)
  }
  return result
})
function move(e) {
  const box=e.currentTarget.getBoundingClientRect()
  hover.value=Math.min(props.points.length-1,Math.max(0,Math.round(((e.clientX-box.left)*width.value/box.width-44)/span.value*(props.points.length-1))))
}
const current=computed(()=>props.points[hover.value])
</script>
<template>
<div class="plot" ref="wrap">
  <svg v-if="points.length" :viewBox="'0 0 '+width+' '+height" role="img" :aria-label="label+' day-to-day'" @pointermove="move" @pointerleave="hover=-1">
    <g v-for="value in ticks" :key="value"><line x1="44" :x2="width-16" :y1="y(value)" :y2="y(value)" stroke="#dce4e1"/><text x="37" :y="y(value)+4" text-anchor="end">{{ value>=10000?(value/1000).toLocaleString('en-US')+'K':value.toLocaleString('en-US') }}</text></g>
    <text v-for="i in labels" :key="i" :x="x(i)" :y="height-4" text-anchor="middle">{{points[i].date.slice(5)}}</text>
    <template v-if="points.length>1"><path :d="line+' L '+x(points.length-1)+' '+y(0)+' L '+x(0)+' '+y(0)+' Z'" :fill="color" opacity=".08"/><path :d="line" fill="none" :stroke="color" stroke-width="2"/></template>
    <circle :cx="x(points.length-1)" :cy="y(points.at(-1).value)" r="4" :fill="color"/>
    <g v-if="current"><line :x1="x(hover)" :x2="x(hover)" y1="12" :y2="height-22" :stroke="color" stroke-dasharray="4 4"/><circle :cx="x(hover)" :cy="y(current.value)" r="4" :fill="color"/></g>
  </svg>
  <p v-else>No data</p>
  <div v-if="current" class="tip" :style="{left:(x(hover)+(x(hover)>width-140?-12:12))+'px',top:Math.max(4,y(current.value)-48)+'px',transform:x(hover)>width-140?'translateX(-100%)':''}"><strong>{{format(current.value)}}</strong><br>{{current.date}}</div>
</div>
</template>
<style scoped>.plot{position:relative;height:224px;margin-top:16px}.plot svg{width:100%;height:100%;display:block}.plot text{font-size:11px;fill:#53665f}.plot p{display:grid;height:100%;place-items:center;color:#53665f}.tip{position:absolute;pointer-events:none;background:white;border:1px solid #c5d2cc;border-radius:6px;padding:4px 8px;font-size:12px}</style>
