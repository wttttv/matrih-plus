<script setup>
import {ref} from 'vue'
import {invoke} from '@tauri-apps/api/core'

const props = defineProps({serial:{type:String,required:true}})
const panel = ref(null), busy = ref(false), feedback = ref('')
async function command(name, args, message) {
  busy.value = true
  feedback.value = ''
  try {
    await invoke(name,{serial:props.serial,...args})
    feedback.value = message
  } catch (error) { feedback.value = String(error) }
  finally { busy.value = false }
}
function close() { feedback.value = ''; panel.value.close() }
</script>
<template>
  <button @click="panel.showModal()">App on the phone</button>
  <dialog ref="panel">
    <h2>Matrih+ on Android</h2>
    <div class="actions">
      <button :disabled="busy" @click="command('open_companion',{agent:false},'The app is open on the phone.')">Open app</button>
      <button :disabled="busy" @click="command('open_companion',{agent:true},'Agent\'s ready. Status is visible on the phone.')">Launch an agent</button>
    </div>
    <p v-if="feedback" role="status">{{ feedback }}</p>
    <button @click="close">Close</button>
  </dialog>
</template>
<style scoped>
dialog { max-width: min(440px,90vw); border:1px solid #9ca9ac; border-radius:12px; padding:20px; }
.actions { display:flex; gap:8px; flex-wrap:wrap; margin:12px 0; }
</style>
