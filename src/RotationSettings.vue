<script setup>
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
const dialog=ref(null), serial=ref(''), form=ref({}), error=ref(''), busy=ref(false)
const emit=defineEmits(['saved'])
const defaults={rotation_url:'',method:'GET',headers_json:'',body_json:'',wait_secs:30,cooldown_secs:30,timeout_secs:60}
async function open(id){
  serial.value=id
  form.value={...defaults}
  error.value=''
  dialog.value.showModal()
  busy.value=true
  try{
    const c=await invoke('get_rotation',{serial:id})
    if(c)form.value={...defaults,...c,headers_json:JSON.stringify(c.headers||{},null,2),
      body_json:JSON.stringify(c.body||{},null,2),timeout_secs:c.timeout_ms/1000||60}
  }catch(e){error.value=String(e)}finally{busy.value=false}
}
function config(){
  const f=form.value
  return {device_serial:serial.value,rotation_url:f.rotation_url.trim(),method:f.method,
    headers: JSON.parse(f.headers_json.trim()||'{}'),body:f.method==='POST'?JSON.parse(f.body_json.trim()||'{}'):null,
    wait_secs:Number(f.wait_secs)>=0?Number(f.wait_secs):30,cooldown_secs:Number(f.cooldown_secs)>=0?Number(f.cooldown_secs):30,timeout_ms:f.timeout_secs>0?Math.round(f.timeout_secs*1000):60000}
}
async function save(){
  if(!serial.value)return
  busy.value=true
  try{ await invoke('save_rotation',{config:config()});emit('saved');dialog.value.close() }
  catch(e){error.value=String(e)}finally{busy.value=false}
}
async function clear(){
  if(!window.confirm('Remove the IP change settings for this device?'))return
  try{await invoke('remove_rotation',{serial:serial.value});emit('saved');dialog.value.close()}catch(e){error.value=String(e)}
}
async function test(){
  busy.value=true
  try{error.value=await invoke('test_rotation',{config:config()})}catch(e){error.value=String(e)}finally{busy.value=false}
}
defineExpose({open})
</script>
<template>
<dialog ref="dialog">
  <h2>Changing IP · {{serial}}</h2>
  <form @submit.prevent="save"><fieldset :disabled="busy">
    <label>URL <input type="url" required v-model="form.rotation_url"></label>
    <label>Method <select v-model="form.method"><option>GET</option><option>POST</option></select></label>
    <label>HTTP Headers (JSON) <textarea v-model="form.headers_json" rows="2"></textarea></label>
    <label v-if="form.method==='POST'">Request body (JSON) <textarea v-model="form.body_json" rows="2"></textarea></label>
    <label>Waiting after shift, c <input type="number" min="0" v-model.number="form.wait_secs"></label>
    <label>Minimum interval, with <input type="number" min="0" v-model.number="form.cooldown_secs"></label>
    <label>Time-out request, with <input type="number" min="1" v-model.number="form.timeout_secs"></label>
    <p v-if="form.last_status">Last request · {{form.last_status}} {{form.last_message}}</p>
    <p v-if="error" role="status">{{error}}</p>
    <button type="submit">Save</button>
    <button type="button" @click="test" :disabled="!form.rotation_url">Check the request</button>
    <button type="button" @click="clear">Remove the settings</button>
    <button type="button" @click="dialog.close()">Back</button>
  </fieldset></form>
</dialog>
</template>
