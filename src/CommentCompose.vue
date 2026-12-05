<script setup>
import {ref, reactive} from 'vue'
import {invoke} from '@tauri-apps/api/core'
const props=defineProps({field:{type:String,default:'comment_lines'},platform:{type:String,default:'threads'}})
const fieldTitle = {
  comment_lines: 'commentary',
  dm_plain: 'message',
  nickname_lines: 'profile',
  username_lines: 'username',
  bio_lines: 'biographies',
}
const value=defineModel({type:String, default:''})
const configured=ref(false)
const tones={natural:"Natural",casual:"Informal",professional:"Business",enthusiastic:"Enthusiastic",concise:"Laconic"}
const warningLabels={duplicate:"Repetitive lines",invalid:"Inappropriate lines",too_long:"It's too long",extra_hashtags:"Extra hashtags",template_too_long:"It's too long"}
const dialog=ref(null), showSettings=ref(false), busy=ref(false), error=ref(''), items=ref([]), selected=ref([]), warnings=ref([]), tested=ref(false)
const draft=reactive({brief:'',language:'',tone:'natural',count:20})
const config=reactive({url:'https://api.openai.com/v1/chat/completions',api_key:'',model:'gpt-4o',provider:''})
const languages=['English','Spanish','Portuguese','French','German','Italian','Dutch','Polish','Swedish','Russian','Ukrainian','Turkish','Arabic','Hebrew','Hindi','Indonesian','Malay','Filipino','Vietnamese','Thai','Japanese','Korean','Simplified Chinese','Traditional Chinese']
let ticket=0
async function open() {
  ++ticket
  busy.value=false; items.value=[]; selected.value=[]; warnings.value=[]; error.value=''; tested.value=false
  try {
    const last=JSON.parse(localStorage.getItem('aiCompose.last') || '{}')
    if (typeof last.brief==='string' && last.brief) draft.brief=last.brief
    if (typeof last.language==='string') draft.language=last.language
    draft.tone=Object.hasOwn(tones,last.tone) ? last.tone : 'natural'
  } catch {}
  draft.count=props.field==='dm_plain' ? 1 : props.field === 'caption_multiline' ? 10 : 20
  configured.value=false
  dialog.value.showModal()
  try {
    configured.value=!!(await invoke('assistant_status'))?.configured
    showSettings.value=!configured.value
    Object.assign(config,await invoke('assistant_settings'))
  } catch(e) { showSettings.value=true; error.value=String(e) }
}
async function save(test) {
  busy.value=true; error.value=''
  try {
    await invoke('save_assistant_settings',{changes:{...config}})
    if(test) { await invoke('ai_compose_test'); tested.value=true }
    configured.value=!!(await invoke('assistant_status'))?.configured
    showSettings.value=!configured.value
  } catch(e) {error.value=String(e)} finally {busy.value=false}
}
async function generate() {
  const id=++ticket
  busy.value=true; error.value=''
  try {
    try {localStorage.setItem('aiCompose.last',JSON.stringify({brief:draft.brief,tone:draft.tone,language:draft.language}))} catch {}
    const result=await invoke('ai_compose',{request:{field:props.field,platform:props.platform,existing:props.field==='caption_spintax'?'':value.value,...draft,count:props.field==='caption_spintax'?null:Number(draft.count)||null}})
    if(id!==ticket)return
    items.value=result.items; selected.value=result.items.map(()=>true); warnings.value=(result.warnings || []).filter(w=>Object.hasOwn(warningLabels,w.code))
  } catch(e) {if(id===ticket)error.value=String(e)} finally {if(id===ticket)busy.value=false}
}
function apply(append) {
  const lines=items.value.filter((_,i)=>selected.value[i]).join('\n')
  value.value=append && value.value.trimEnd() ? value.value.trimEnd()+'\n'+lines : lines
  dialog.value.close()
}
</script>
<template>
<button type="button" @click="open">Prepare {{fieldTitle[field] ?? 'signature'}} AI</button>
<dialog ref="dialog" @close="ticket++">
  <h3>{{fieldTitle[field] ?? 'Signed'}} · {{platform === 'threads' ? 'Threads' : 'Instagram'}}</h3>
  <button type="button" @click="showSettings=!showSettings">Assistant settings</button>
  <fieldset v-if="showSettings" @input="tested=false"><legend>Model</legend>
    <label>API format<select v-model="config.provider"><option value="">Automatically</option><option value="openai_compatible">OpenAI-compatible</option><option value="anthropic">Anthropic</option></select></label>
    <label>API address<input v-model="config.url"></label><label>API key<input type="password" v-model="config.api_key" autocomplete="off"></label>
    <label>Model<input v-model="config.model"></label><button type="button" :disabled="busy" @click="save(false)">Save</button> <button type="button" :disabled="busy" @click="save(true)">Check the connection</button>
    <span v-if="tested">Connection verified</span>
  </fieldset>
  <template v-if="configured">
  <label>Task<textarea v-model="draft.brief" maxlength="2000"></textarea></label>
  <label>Language<select v-model="draft.language"><option value="">Automatically</option><option v-for="lang in languages" :key="lang">{{lang}}</option></select></label>
  <label>Tone<select v-model="draft.tone"><option v-for="(label,key) in tones" :key="key" :value="key">{{label}}</option></select></label>
  <label v-if="field!=='caption_spintax' && field!=='dm_plain'">Number of<input type="number" v-model.number="draft.count" min="1" max="50"></label>
  <button type="button" :disabled="busy || !draft.brief.trim()" @click="generate">{{field==='dm_plain'?'Create text':'Create options'}}</button>
  </template>
  <p v-if="error" role="alert">{{error}}</p>
  <p v-for="w in warnings" :key="w.code">{{warningLabels[w.code]}} · {{w.count}}</p>
  <template v-if="items.length && ['caption_spintax','dm_plain'].includes(field)"><pre>{{items[0]}}</pre><button type="button" @click="value=items[0]; dialog.close()">Use it</button></template>
  <template v-else-if="items.length"><button type="button" @click="selected=items.map(()=>!selected.every(Boolean))">Pick or drop everything</button>
    <label v-for="(item,i) in items" :key="i"><input type="checkbox" v-model="selected[i]">{{item.replaceAll('###','\n')}}</label>
    <button type="button" :disabled="!selected.some(Boolean)" @click="apply(true)">Add</button> <button type="button" :disabled="!selected.some(Boolean)" @click="apply(false)">Replace</button>
  </template>
  <button type="button" @click="dialog.close()">Close</button>
</dialog>
</template>
<style scoped>dialog{max-width:38rem;max-height:82vh;overflow:auto}label{display:block;margin:.6rem 0}textarea{display:block;width:100%}</style>
