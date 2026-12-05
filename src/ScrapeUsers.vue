<script setup>
import {computed, ref, watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {emit as broadcast} from '@tauri-apps/api/event'
import {copyParameters, taskDeviceLabel} from './taskPresentation'

const props=defineProps({phones:Array,platforms:Array})
const emit=defineEmits(['notice','tasks'])
const dialog=ref(null), platform=ref(''), serials=ref([]), preview=ref(null)
const values=ref({}), busy=ref(false), queued=ref(false), error=ref(''), duplicated=ref(false)
const maximum=computed(()=>duplicated.value?10000:1000)
const defaults={scrape_mode:'followers',target_username:'',search_keyword:'',max_scrape_count:50}
const labels={instagram:'Instagram',threads:'Threads',followers:'Followers',following:'Following',keyword:'Account search'}
const available=computed(()=>props.phones.filter(phone=>!phone.state || phone.state==='device'))
const physical=phone=>phone.real_serial || phone.serial
let generation=0, revision=0, timer
let saved=Promise.resolve()
let editable=false

function persist(){
  clearTimeout(timer)
  timer=null
  const settings={...values.value}
  saved=saved.catch(()=>{}).then(()=>invoke('save_scrape_users_settings',{settings}))
  return saved
}

watch([serials,platform,values],()=>{revision++;preview.value=null},{deep:true,flush:'sync'})
watch(values,()=>{
  if(!editable)return
  clearTimeout(timer)
  timer=setTimeout(()=>persist().catch(e=>emit('notice',String(e))),400)
},{deep:true,flush:'sync'})

async function open(selection=[],row=null){
  const ticket=++generation
  editable=false
  duplicated.value=!!row
  queued.value=false
  error.value=''
  preview.value=null
  busy.value=true
  if(!dialog.value.open)dialog.value.showModal()
  try{
    if(timer)await persist().catch(()=>{})
    await saved.catch(()=>{})
    const [stored,snapshot]=await Promise.all([
      invoke('load_scrape_users_settings'),
      row?copyParameters(invoke,row):null,
    ])
    if(ticket!==generation)return
    const previous={...row?.config,...snapshot}
    const source=row?{...stored,...previous,scrape_mode:previous.mode ?? previous.scrape_mode ?? stored?.scrape_mode}:stored
    values.value={...defaults,...Object.fromEntries(Object.keys(defaults)
      .filter(key=>typeof source?.[key]===typeof defaults[key])
      .map(key=>[key,source[key]]))}
    if(!['followers','following','keyword'].includes(values.value.scrape_mode))values.value.scrape_mode='followers'
    if(!Number.isInteger(values.value.max_scrape_count)||values.value.max_scrape_count<1||values.value.max_scrape_count>maximum.value)
      values.value.max_scrape_count=50
    platform.value=props.platforms.includes(row?.platform)?row.platform:props.platforms[0]
    serials.value=[...new Set(available.value.filter(phone=>selection.includes(phone.serial)||selection.includes(physical(phone))).map(physical))]
    editable=!row
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

function request(){
  const input=values.value
  const max=Number(input.max_scrape_count)||50
  if(!Number.isInteger(max)||max<1||max>maximum.value)throw Error('The limit should be an integer from 1 to '+maximum.value)
  const targetUsername=input.target_username.split('\n').map(name=>name.trim()).filter(Boolean)
    .map(name=>name.startsWith('@')?name:'@'+name).join('\n')
  if(input.scrape_mode==='keyword'?!input.search_keyword.trim():!targetUsername)
    throw Error(input.scrape_mode==='keyword'?'Enter the search query':'Enter account names')
  return {
    serials:[...serials.value], mode:input.scrape_mode,
    targetUsername, searchKeyword:input.search_keyword, maxScrapeCount:max, selectedPlatform:platform.value,
  }
}

async function plan(run){
  if(busy.value||!serials.value.length||queued.value)return
  const ticket=generation, version=revision
  busy.value=true
  error.value=''
  try{
    const args=request()
    const current=await invoke('preview_scrape_now',args)
    if(ticket!==generation||version!==revision)return
    const changed=preview.value && JSON.stringify(preview.value.targets)!==JSON.stringify(current.targets)
    preview.value=current
    if(!run||!current.targets.length)return
    if(changed){error.value='Assignments changed. Review the preview again.';return}
    const result=await invoke('scrape_now',{...args,expected:current.targets})
    if(ticket!==generation)return
    queued.value=!!result.ids.length
    if(queued.value){
      await broadcast('reload_tasks',{})
      emit('notice','The tasks of collecting users are created: '+result.ids.length)
    }
    if(result.errors.length)error.value=result.errors.join(' · ')
  }catch(e){if(ticket===generation)error.value=String(e)}
  finally{if(ticket===generation)busy.value=false}
}

async function openFolder(){
  try {await invoke('open_scrape_download')}catch(e){error.value=String(e)}
}
function close(){
  if(busy.value)return
  if(timer)persist().catch(e=>emit('notice',String(e)))
  editable=false
  generation++
  dialog.value.close()
}
defineExpose({open})
</script>

<template>
  <dialog ref="dialog" aria-labelledby="scrape-title" @cancel.prevent="close">
    <h2 id="scrape-title">Collect users</h2>
    <fieldset :disabled="busy||queued">
      <label>Platform <select v-model="platform">
        <option v-for="name in platforms" :key="name" :value="name">{{labels[name]}}</option>
      </select></label>
      <fieldset><legend>Devices</legend>
        <p v-if="!available.length">No devices available.</p>
        <label v-for="phone in available" :key="phone.serial"><input type="checkbox" v-model="serials" :value="physical(phone)">{{phone.model}} · {{physical(phone)}}</label>
      </fieldset>
      <label>Gather <select v-model="values.scrape_mode">
        <option v-for="mode in ['followers','following','keyword']" :key="mode" :value="mode">{{labels[mode]}}</option>
      </select></label>
      <label v-if="values.scrape_mode==='keyword'">Search query <textarea v-model="values.search_keyword" :rows="3"/></label>
      <label v-else>Account names, one per line <textarea v-model="values.target_username" placeholder="@username" :rows="5"/></label>
      <label>Maximum names <input v-model.number="values.max_scrape_count" type="number" min="1" :max="maximum" step="1"></label>
    </fieldset>
    <template v-if="preview">
      <p v-if="!preview.targets.length">No eligible assignments.</p>
      <ul v-else><li v-for="(item,i) in preview.targets" :key="i">
        {{taskDeviceLabel(phones,item.serial)}} · {{item.term}} · Android {{item.user ?? 'current-user'}}
      </li></ul>
      <p v-for="issue in preview.issues.errors" :key="issue">{{issue}}</p>
    </template>
    <p v-if="error" role="alert">{{error}}</p>
    <div class="actions">
      <button :disabled="busy||queued||!serials.length" @click="plan(false)">Preview</button>
      <button :disabled="busy||queued||!serials.length" @click="plan(true)">Run</button>
      <button v-if="queued" @click="close();emit('tasks')">View tasks</button>
      <button :disabled="busy" @click="openFolder">Unload folder</button>
      <button :disabled="busy" @click="close">Close</button>
    </div>
  </dialog>
</template>

<style scoped>
dialog{width:min(41rem,calc(100vw - 3rem));max-height:85vh;overflow:auto}
label{display:block;margin:.5rem 0}
fieldset{margin:.65rem 0}
textarea{display:block;width:100%;box-sizing:border-box;margin-top:.25rem}
.actions{display:flex;flex-wrap:wrap;gap:.5rem;margin-top:.8rem}
</style>
