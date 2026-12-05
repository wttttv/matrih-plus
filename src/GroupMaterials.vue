<script setup>
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
const emit=defineEmits(['open'])
const groups=ref([]),dialog=ref(null),name=ref(''),platform=ref('tiktok'),error=ref(''),busy=ref(false)
async function open(){
  dialog.value.showModal();error.value=''
  try {groups.value=await invoke('material_groups')} catch(e){error.value=String(e)}
}
async function create(){
  if(busy.value || !name.value.trim())return
  busy.value=true
  try {
    await invoke('material_group_create',{name:name.value,platform:platform.value})
    groups.value=await invoke('material_groups');name.value=''
  } catch(e){error.value=String(e)} finally{busy.value=false}
}
</script>
<template>
<button @click="open">Group materials</button>
<dialog ref="dialog"><h2>Group materials</h2>
  <div v-for="g in groups" :key="g.id" class="group-row"><strong>{{g.name}}</strong><button @click="dialog.close();emit('open',g.id)">Materials</button></div>
  <form @submit.prevent="create"><label>The new group <input v-model="name" placeholder="Name of the group"></label>
    <select v-model="platform" aria-label="Platform"><option value="tiktok">TikTok</option><option value="instagram">Instagram</option><option value="threads">Threads</option></select>
    <button :disabled="busy || !name.trim()">Create</button></form>
  <p v-if="error" class="error">{{error}}</p><button @click="dialog.close()">Close</button>
</dialog>
</template>
<style scoped>.group-row,form{display:flex;align-items:center;gap:8px;margin:12px 0;flex-wrap:wrap}</style>
