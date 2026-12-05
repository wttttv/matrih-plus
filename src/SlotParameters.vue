<script setup>
import { reactive, ref, computed } from 'vue'
import { targetApp } from './warmupPlatforms'
const props=defineProps({slot:Object})
const emit=defineEmits(['save','cancel'])
const brand=targetApp()
const platformPackage=p=>p==='threads'?'com.instagram.barcelona':'com.instagram.android'
const p=props.slot.script_args?.platform || (brand==='threads'?'threads':'instagram')
const common={platform:p,enable_multi_account:false,rotate_proxy:false,switch_account_method:'profile',official_packages:[platformPackage(p)],clone_package_prefix:'',min_interval:0,max_interval:0,initial_delay_min:0,initial_delay_max:0}
const ai={generate_by_chatgpt:false,chatgpt_settings:{url:'https://api.openai.com/v1/chat/completions',api_key:'',model:'gpt-4o-mini',system_prompt:''}}
const post={placement:'reel',post_way:'addButton',content_type:0,image_count:1,add_sound:'-1',sound_name:'',custom_sound_keyword:'',sound_wait_time:10,sound_wait_time_min:10,sound_wait_time_max:15,upload_wait_time:30,upload_wait_time_min:30,upload_wait_time_max:60,origin_sound_volume:50,add_sound_volume:50,ai_label:false,captions:'',caption_format:'multiline',material_source:'materialLibrary',material_path:'',materials_tags:'',tasks_per_account:1,save_draft:false,enable_schedule_reels:false,schedule_reels_time:'',story_link:'',story_link_text:'',mark_material_used:true,enable_setup_cover:false,trial_reel:false,post_ratio:'default'}
const warm={min_duration:30,max_duration:60,browse_mode:'for_you',follow_probable:50,like_probable:50,collect_probable:50,comment_probable:50,repost_probable:0,topic:'#fyp #foryou #viral',comment:'Great video!\nLove this content!\nAwesome!',insert_emoji:false,comment_order:'random',comment_mode:'post_comment'}
const followBack={enable_send_message:false,message_content:'',insert_emoji:false}
const isPost=props.slot.script_name==='post'
const isWarmup=props.slot.script_name==='account_warmup'
const isFollowBack=props.slot.script_name==='follow_back'
const usesAi=isPost||isWarmup
const settings=isPost?post:isWarmup?warm:isFollowBack?followBack:{}
const defaults={...common,...settings,...(usesAi?ai:{})}
const saved=props.slot.script_args || {}
const form=reactive(Object.fromEntries(Object.keys(defaults).map(k=>[k,saved[k]??defaults[k]])))
if(usesAi)form.chatgpt_settings={...ai.chatgpt_settings,...saved.chatgpt_settings}
if(isWarmup&&saved.follow_probable==null && saved.floow_probable!=null)form.follow_probable=saved.floow_probable
function minutes(raw){let n=Number(raw??1200)/60;while(n>60&&n%60===0)n/=60;return Number.isFinite(n)?Math.max(5,Math.min(60,Math.round(n))):20}
const low=ref(minutes(saved.task_duration_min??saved.task_duration)),high=ref(minutes(saved.task_duration_max??saved.task_duration))
if(isWarmup){
  if(Array.isArray(saved.view_duration))[form.min_duration,form.max_duration]=saved.view_duration
  if(Array.isArray(saved.task_duration_range))[low.value,high.value]=saved.task_duration_range
}
function normalizeRoute(){
 if(isPost && form.platform==='instagram' && (form.post_way==='share'||['post','story'].includes(form.placement)))form.post_way='addButton'
}
normalizeRoute()
function syncRange(k){
 for(const base of ['sound_wait_time','upload_wait_time']){
  if(k===base+'_min'||k===base+'_max'){
   const min=base==='sound_wait_time'?5:30,max=base==='sound_wait_time'?30:300
   const bound=Math.max(min,Math.min(max,Number(form[k])||min))
   form[k]=bound
   const other=k.endsWith('_min')?base+'_max':base+'_min'
   form[other]=k.endsWith('_min')?Math.max(bound,form[other]):Math.min(bound,form[other])
   form[base]=Math.round((form[base+'_min']+form[base+'_max'])/2)
  }
 }
}
const packages=ref(Array.isArray(form.official_packages)?form.official_packages.join(', '):platformPackage(p))
const platformOptions=new Map()
let lastPlatform=form.platform
const labels={platform:'Platform',enable_multi_account:'Multiple accounts',rotate_proxy:'IP rotation',switch_account_method:'Switching accounts',clone_package_prefix:'Clone prefix',min_interval:'Interval from, min',max_interval:'Interval before, min',initial_delay_min:'Initial delay from, min',initial_delay_max:'Initial delay to, uh, min',placement:'Publication format',post_way:'Method of publication',content_type:'Type of material',image_count:'Number of images',add_sound:'Sound mode',sound_name:'Name of the sound',custom_sound_keyword:'Searching for sound',sound_wait_time:'Waiting for sound, with',sound_wait_time_min:'Expectation of sound from, with',sound_wait_time_max:'Waiting for sound before, with',upload_wait_time:'Waiting for loading, with',upload_wait_time_min:'Waiting to load from, with',upload_wait_time_max:'Waiting to load before, with',origin_sound_volume:'Loudness of the original',add_sound_volume:'Loudness of the track',ai_label:'Label AI',captions:'Signatures',caption_format:'Signature format',material_source:'Source of material',material_path:'Folder of materials',materials_tags:'Tags for materials',tasks_per_account:'Task on the account',save_draft:'Save the draft',enable_schedule_reels:'Schedule Reel on Instagram',schedule_reels_time:'Reel\'s exit time',story_link:'A reference in history',story_link_text:'Sticker text',mark_material_used:'Note the material used',enable_setup_cover:'Customize the cover',trial_reel:'Trial Reel',post_ratio:'Proportions',min_duration:'View from, with',max_duration:'View before, with',browse_mode:'Tape',follow_probable:'Follow, %',like_probable:'I like it, %',collect_probable:'Conservation, %',comment_probable:'Commentary, %',repost_probable:'Repost, %',topic:'Topics',comment:'Commentary texts',insert_emoji:'Add an emoji',comment_order:'Order of comment',comment_mode:'Mode of comment',generate_by_chatgpt:'Generation through ChatGPT'}
const choices={platform:brand==='all'?['instagram','threads']:[brand],switch_account_method:['profile','settings'],placement:['reel','post','story'],post_way:['addButton','share','useSound'],content_type:[0,1,2],material_source:['materialLibrary','localFolder'],caption_format:['multiline','spintax'],post_ratio:['default','portrait','square'],comment_order:['random','sequential'],comment_mode:['post_comment','reply_comment'],browse_mode:['for_you','following','search']}
const captions={instagram:'Instagram',threads:'Threads',profile:'Through profile',settings:'Through settings',reel:'Reel',post:'Post on tape',story:'History',addButton:'Through +',share:'Share',useSound:'Use sound',materialLibrary:'Media library',localFolder:'Mac folder',multiline:'By the lines',spintax:'Spintax',default:'Reference',square:'Square',portrait:'Portrait',random:'Accidentally',sequential:'Orderly',post_comment:'Commentary to publication',reply_comment:'Response to the comment',for_you:'Recommendations',following:'Following',search:'Search'}
Object.assign(labels,{enable_send_message:'Send a message after you subscribe',message_content:'Text of the communication'})
function optionLabel(k,v){return k==='content_type'?['Video','Images','Text only'][Number(v)]:captions[v]||v}
function visible(k) {
 const ig=form.platform==='instagram', reel=ig&&form.placement==='reel', story=ig&&form.placement==='story'
 if(k==='switch_account_method')return form.enable_multi_account
 if(!isPost)return k!=='repost_probable'||!ig
 if(['placement','ai_label','enable_setup_cover'].includes(k))return ig
 if(k==='post_way'||k==='trial_reel'||k==='enable_schedule_reels')return reel
 if(k==='schedule_reels_time')return reel&&form.enable_schedule_reels
 if(k==='story_link')return story
 if(k==='story_link_text')return story&&form.story_link
 if(k==='image_count')return Number(form.content_type)===1
 if(k==='save_draft')return !ig
 if(k==='post_ratio')return ig&&form.placement==='post'
 if(k==='add_sound')return false
 if(k==='sound_name')return reel&&form.post_way==='useSound'
 if(k==='custom_sound_keyword')return (story||reel)&&form.add_sound==='custom'&&form.post_way!=='useSound'
 if(k.endsWith('_volume'))return (story||reel)&&(form.post_way==='useSound'||['1','custom'].includes(String(form.add_sound)))
 if(['sound_wait_time','upload_wait_time'].includes(k))return false
 if(k==='material_path')return Number(form.content_type)!==2&&form.material_source==='localFolder'
 if(k==='materials_tags')return Number(form.content_type)!==2&&form.material_source==='materialLibrary'
 if(k==='material_source'||k==='mark_material_used')return Number(form.content_type)!==2
 return true
}
function options(k){
 if(k==='content_type'&&form.platform==='instagram')return [0,1]
 if(k==='post_way')return ['addButton','useSound']
 return choices[k]
}
function changeField(k){
 normalizeRoute()
 if(k==='platform'){
   platformOptions.set(lastPlatform,{packages:packages.value,prefix:form.clone_package_prefix})
   const stored=platformOptions.get(form.platform)
   packages.value=stored?.packages??platformPackage(form.platform)
   form.clone_package_prefix=stored?.prefix??''
   lastPlatform=form.platform
   if(isPost&&form.platform==='instagram'){form.save_draft=false;if(Number(form.content_type)===2)form.content_type=0}
 }
}
const sections=[['Launch',Object.keys(common).filter(k=>k!=='official_packages')]]
if(Object.keys(settings).length)sections.push([isPost?'Publish':isWarmup?'Account warm-up':'Follow back',Object.keys(settings)])
const valid=computed(()=>{
  if(!isFollowBack||!form.enable_send_message)return true
  if(typeof form.message_content!=='string')return false
  const message=form.message_content.trim()
  return message.length>0&&new TextEncoder().encode(message).length<=4000&&!message.includes('\0')
})
function save(){
  if(!valid.value)return
  const a={...form,_source:'slot',official_packages:packages.value.split(',').map(s=>s.trim()).filter(Boolean)}
  if(isWarmup)Object.assign(a,{task_duration_min:Math.round(low.value*60),task_duration_max:Math.round(high.value*60),task_duration:Math.round((low.value+high.value)*30)})
  emit('save',JSON.parse(JSON.stringify(a)))
}
</script>
<template>
<form @submit.prevent="save" class="slot-settings">
<h3>Slot settings · {{slot.start_time}}</h3>
<fieldset v-for="[title,fields] in sections" :key="title"><legend>{{title}}</legend>
<label v-for="k in fields.filter(visible)" :key="k">{{labels[k]}}
<select v-if="choices[k]" v-model="form[k]" @change="changeField(k)"><option v-for="v in options(k)" :value="v">{{optionLabel(k,v)}}</option></select>
<input v-else-if="typeof defaults[k]==='boolean'" type="checkbox" v-model="form[k]">
<input v-else-if="typeof defaults[k]==='number'" type="number" min="0" :max="k.endsWith('_probable') ? 100 : undefined" v-model.number="form[k]" @change="syncRange(k)" required>
<textarea v-else-if="['captions','comment','message_content'].includes(k)" v-model="form[k]"/>
<input v-else v-model="form[k]"></label>
<label v-if="title==='Launch'">Comma packages<input v-model="packages"></label>
<template v-if="title==='Account warm-up'"><label>Duration from, min<input type="number" min="5" max="60" v-model.number="low" required></label><label>Duration up to, mins<input type="number" :min="low" max="60" v-model.number="high" required></label></template>
</fieldset>
<label v-if="usesAi"><input type="checkbox" v-model="form.generate_by_chatgpt"> {{labels.generate_by_chatgpt}}</label>
<fieldset v-if="usesAi && form.generate_by_chatgpt"><legend>ChatGPT</legend><label v-for="(label,k) in {url:'URL',api_key:'API key',model:'Model',system_prompt:'System instruction'}">{{label}}<input v-model="form.chatgpt_settings[k]" :type="k==='api_key'?'password':'text'"></label></fieldset>
<p v-if="!valid" role="alert">Enter a non-empty message up to 4,000 bytes.</p>
<button type="submit" :disabled="!valid">Save the parameters</button> <button type="button" @click="emit('cancel')">Cancel</button>
</form>
</template>
<style scoped>fieldset{display:grid;grid-template-columns:repeat(auto-fit,minmax(210px,1fr));gap:12px;margin:16px 0;padding:12px}label{display:flex;gap:6px;flex-direction:column;align-items:flex-start}input,select,textarea{max-width:100%}</style>
