<script setup>
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { targetApp } from './warmupPlatforms.js'
const props=defineProps({ phones:Array })
const dialog=ref(null), targets=ref([]), value=ref(''), users=ref([]), issues=ref([]), busy=ref(false), message=ref('')
const key=p=>p.real_serial||p.serial
let sequence=0
let firstSerial=''
let edited=false
const detecting=ref(false), detectionFailed=ref(false), progress=ref(0), probing=ref(false)
async function detect(){
  const seq=sequence
  detectionFailed.value=false
  detecting.value=true
  try {
    const found=await invoke('list_device_users',{serial:firstSerial})
    if(seq===sequence){users.value=found;message.value=''}
  } catch {
    if(seq===sequence){users.value=[];detectionFailed.value=true;message.value='The user list is not available. You can enter the number manually.'}
  } finally {if(seq===sequence)detecting.value=false}
}
async function open(devices){
  if(!devices.length)return
  detectionFailed.value=false
  edited=false
  const seq=++sequence
  targets.value=[...new Set(devices.map(key))]
  value.value=''; users.value=[]; issues.value=[]; message.value='';busy.value=false;detecting.value=false
  try{
    const first=devices[0]
    firstSerial=first.serial
    if(devices.length===1){
      const saved=await invoke('get_work_profile_user',{serial:first.serial})
      if(seq!==sequence)return
      if(!edited)value.value=String(saved??'')
    }
    if(seq===sequence){dialog.value.showModal();await detect()}
  }catch{if(seq===sequence){if(!dialog.value.open)dialog.value.showModal();users.value=[];detectionFailed.value=true;message.value='The user list is not available. You can enter the number manually.'}}

}
function changed(){edited=true;issues.value=[];message.value=''}
async function save(){
  const id=value.value.trim()
  if(!targets.value.length)return
  if(id && !/^\d+$/.test(id)){message.value='You need an entire Android user number';return}
  busy.value=true;message.value=''
  try{
    if(id && id!=='0' && !issues.value.length){
      probing.value=true; progress.value=0
      const failures=[]
      const platform=targetApp()==='threads'?'threads':'instagram'
      for(const serial of targets.value){
        const phone=props.phones.find(p=>key(p)===serial)
        try{
          const result=await invoke('probe_work_profile_user',{serial:phone?.serial||serial,userId:id,platform})
          if(!result.user_exists)failures.push(serial+' • User not found')
          else {
            const missing=result.packages.filter(item=>!item.present).map(item=>item.package)
            if(missing.length)failures.push(serial+' • not present; '+missing.join(', '))
          }
        }catch{/* Пропускаем недоступное устройство. */}finally{progress.value++}
      }
      if(failures.length){issues.value=failures;return}
    }
    await invoke('set_work_profile_user',{serials:[...targets.value],userId:id})
    dialog.value.close()
  }catch(e){message.value=String(e)}finally{busy.value=false;probing.value=false}
}
defineExpose({open})
</script>
<template>
<dialog ref="dialog" @close="sequence++">
  <h2>Android work profile</h2>
  <form @submit.prevent="save"><fieldset :disabled="busy">
    <p v-for="serial in targets" :key="serial">{{serial}}</p>
    <label>User number <input v-model="value" inputmode="numeric" placeholder="0" @input="changed"></label>
    <p v-if="detecting">Identify Android users…</p>
    <button v-if="detectionFailed" type="button" @click="detect">Update the user list</button>
    <div v-if="users.length">
      <button v-for="user in users" :key="user.id" type="button" @click="value=user.id;changed()">{{user.id}} · {{user.name}}{{user.is_primary?' • The main user':''}}{{user.is_work_profile?' • Work profile':''}}{{user.running?'':' · stopped'}}</button>
    </div>
    <p v-if="users.length && !users.some(user=>user.is_work_profile)">No work profile found.</p>
    <p v-if="probing && targets.length>1">Devices tested {{progress}} of {{targets.length}}</p>
    <p v-for="issue in issues" :key="issue">{{issue}}</p>
    <p v-if="message" role="status">{{message}}</p>
    <button type="submit" :disabled="!targets.length">{{issues.length?'Keep it anyway':'Save'}}</button>
    <button type="button" @click="dialog.close()">Back</button>
  </fieldset></form>
</dialog>
</template>
