<script setup>
import { ref, computed, onMounted, onBeforeUnmount, nextTick, watch } from 'vue'
import { invoke, convertFileSrc } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import MaterialField from './MaterialField.vue'

const props = defineProps({ initialGroup: {type: Number, default: 0} })
const snapshot = ref({ items: [], tags: [], groups: [], accounts: [] })
const fields = {
  title: 'Signed',
  username: 'User',
  no: 'All right',
  group_id: 'Group',
}
const tagFilter = ref(0),
  group = ref(props.initialGroup),
  page = ref(1),
  size = ref(20)
const mode = ref(['list','table'].includes(localStorage.getItem('materialViewMode')) ? 'table' : 'grid')
const tabular=computed(()=>mode.value==='table')
const cell=computed(()=>tabular.value?'td':'div')
async function removeOne(id){
  await invoke('material_remove',{scope:'one',id,groupId:group.value})
  await refresh()
}
const groupItems = computed(() =>
  snapshot.value.items.filter(
    (m) => !group.value || m.group_id === group.value,
  ),
)
const filtered = computed(() =>
  groupItems.value.filter(
    (m) => !tagFilter.value || m.tags.includes(tagFilter.value),
  ),
)
const pages = computed(() =>
  Math.max(1, Math.ceil(filtered.value.length / size.value)),
)
const visible = computed(() =>
  filtered.value.slice((page.value - 1) * size.value, page.value * size.value),
)
const used = computed(() => groupItems.value.filter((m) => m.used).length)
const selected = ref([]),
  busy = ref(false),
  error = ref(''),
  info = ref('')
const dialog = ref(null),
  action = ref(''),
  currentId = ref(null),
  pending = ref([]),
  tagIds = ref([]),
  value = ref(''),
  cleanup = ref(null)
const current = computed(() =>
  snapshot.value.items.find((m) => m.id === currentId.value),
)
const newTag = ref(''),
  fieldRefs = new Map()
watch(group,()=>{selected.value=[]})
watch([tagFilter, group, size], () => {
  page.value = 1
})
watch(mode, (m) => localStorage.setItem('materialViewMode', m))
async function refresh() {
  snapshot.value = await invoke('material_list')
  page.value = Math.min(page.value, pages.value)
  selected.value = selected.value.filter((id) =>
    snapshot.value.items.some((m) => m.id === id),
  )
  if (!snapshot.value.tags.some((t) => t.id === tagFilter.value))
    tagFilter.value = 0
}
async function run(fn) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  info.value = ''
  try {
    await fn()
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}
let unsubscribe, mounted=false
function refreshOnReturn(){if(!busy.value) run(refresh)}
onMounted(async ()=>{
  mounted=true
  window.addEventListener('focus',refreshOnReturn)
  const off=await listen('material-updated',refreshOnReturn)
  if(!mounted){off();return}
  unsubscribe=off;run(refresh)
})
onBeforeUnmount(()=>{mounted=false;window.removeEventListener('focus',refreshOnReturn);unsubscribe?.()})
function show(kind, id = null) {
  action.value = kind
  currentId.value = id
  tagIds.value = []
  value.value =
    kind === 'group_id' ? String(group.value) : kind === 'no' ? '0' : ''
  if (!dialog.value.open) dialog.value.showModal()
}
function resetDialog() {
  const shouldImport=action.value==='import' && pending.value.length>0
  action.value=''
  if(shouldImport) run(importFiles)
  else tagIds.value=[]
}
function close() {
  dialog.value.close()
}
async function pick() {
  const paths = await invoke('material_pick', { gallery: false })
  if (!paths.length) return
  pending.value = paths
  if (snapshot.value.tags.length) show('import')
  else await importFiles()
}
async function importFiles() {
  const before=new Set(visible.value.map(m=>m.id))
  const preset=[...tagIds.value]
  const imported = await invoke('material_import', {
    paths: pending.value, groupId: group.value, tags: [],
  })
  pending.value = []
  if (dialog.value.open) close()
  await refresh()
  const newIds=visible.value.filter(m=>!before.has(m.id)).map(m=>m.id)
  if(preset.length && newIds.length) await tags(newIds,preset,true)
  info.value = imported
}
let saves=Promise.resolve()
function saveInline(id,key,v){
  saves=saves.then(()=>field([id],key,v,true)).catch(e=>{error.value=String(e)})
}
async function field(ids, key, v, single=false) {
  if(key==='no' || key==='group_id') v=Math.max(0,Number.parseInt(String(v),10)||0)
  await invoke('material_field', { ids, field: key, value: String(v), single })
  await refresh()
}
async function tags(ids, chosen, add) {
  await invoke('material_tag_items', { ids, tags: chosen, add })
  await refresh()
}
async function editTag(id, name) {
  await invoke('material_tag', { id, name })
  newTag.value = ''
  await refresh()
}
function advance(i, key, dir) {
  const other = visible.value[i + dir]
  if (other) nextTick(() => fieldRefs.get(other.id + ':' + key)?.edit())
}
async function openCleanup() {
  cleanup.value = await invoke('material_cleanup_preview')
  show('used')
}
async function apply() {
  if (action.value === 'import') return importFiles()
  if (action.value in fields)
    await field(selected.value, action.value, value.value)
  else if (['addTags', 'removeTags'].includes(action.value))
    await tags(selected.value, tagIds.value, action.value === 'addTags')
  else {
    await invoke('material_remove', {
      scope: action.value,
      id: currentId.value,
      groupId: group.value,
    })
    await refresh()
  }
  selected.value = []
  close()
}
const titles = {
  manage: 'Tag management',
  detail: 'View of material',
  import: 'Tags for added files',
  addTags: 'Add tags',
  removeTags: 'Tags off',
  all: 'Clear the library?',
  used: 'Remove used materials?',
}
const editTitles = {
  title: 'Signature',
  username: 'Ask the user',
  no: 'Settle',
  group_id: 'Move it to the group',
}
function toggleAll() {
  selected.value =
    visible.value.every(m=>selected.value.includes(m.id))
      ? []
      : visible.value.map((m) => m.id)
}
</script>
<template>
  <section class="materials">
    <div class="material-heading">
      <h1>Materials</h1>
      <button :disabled="busy" @click="run(pick)">Add files</button>
    </div>
    <div class="material-tools">
      <select v-if="snapshot.groups.length" v-model="group" aria-label="Group">
        <option :value="0">All groups</option>
        <option v-for="g in snapshot.groups" :value="g.id">{{ g.name }}</option>
      </select>
      <select v-model="tagFilter" aria-label="Tagged filter">
        <option :value="0">All tags</option>
        <option v-for="t in snapshot.tags" :key="t.id" :value="t.id">
          {{ t.name }} ({{
            snapshot.items.filter((m) => m.tags.includes(t.id)).length
          }})
        </option>
      </select>
      <button @click="show('manage')">Tag management</button>
      <button @click="mode = mode === 'grid' ? 'table' : 'grid'">
        {{ mode === 'grid' ? 'List' : 'Grid' }}
      </button>
      <button @click="run(refresh)">Refresh</button>
      <button @click="run(openCleanup)">Remove used ones</button>
      <button @click="show('all')">Clear everything</button>
    </div>
    <p>Freely {{ groupItems.length - used }} • Used {{ used }}</p>
    <p v-if="busy" role="status">Performed…</p>
    <p v-if="error && !dialog?.open" role="alert" class="error">{{ error }}</p>
    <p v-if="info" role="status">{{ info }}</p>
    <div v-if="visible.length" class="material-tools">
      <label
        ><input
          type="checkbox"
          :checked="visible.every(m=>selected.includes(m.id))"
          @change="toggleAll"
        />
        Select this page</label
      >
      <template v-if="selected.length"
        ><span>Selected {{ selected.length }}</span
        ><button v-for="(name, key) in editTitles" @click="show(key)">
          {{ name }}</button
        ><button @click="show('addTags')">Add tags</button
        ><button @click="show('removeTags')">Tags off</button></template
      >
    </div>
    <datalist id="material-accounts">
      <option v-for="a in snapshot.accounts.filter(a=>a.toLowerCase().includes(value.trim().toLowerCase())).slice(0,8)" :value="a" />
    </datalist>
    <div :class="['material-items',mode]">
      <component :is="tabular?'table':'div'" class="collection">
        <thead v-if="tabular && visible.length"><tr>
          <th v-for="h in ['№','Viewing','Type','Tags','All right','Signed','User','Group','Actions']" scope="col" :key="h">{{h}}</th>
        </tr></thead>
        <component :is="tabular?'tbody':'div'" class="rows">
          <component :is="tabular?'tr':'article'" v-for="(m,i) in visible" :key="m.id">
            <component :is="cell"><label class="material-id"><input type="checkbox" v-model="selected" :value="m.id">
              № {{(page-1)*size+i+1}} · {{m.used?'Used':'Free to go'}}</label></component>
            <component :is="cell"><button class="thumbnail" :aria-label="'View '+m.name" @click="show('detail',m.id)">
              <video v-if="m.content_type===0" :src="convertFileSrc(m.path)" muted preload="metadata"></video>
              <img v-else :src="convertFileSrc(m.path)" alt="" loading="lazy">
            </button></component>
            <component :is="cell" class="file-name" :title="m.name">{{m.content_type===0?'Video':'Image:'}}<span v-if="!tabular"> · {{m.name}}</span></component>
            <component :is="cell">
        <div class="material-tags">
          <button
            v-for="t in snapshot.tags.filter((t) => m.tags.includes(t.id))"
            :title="'Tag off ' + t.name"
            @click="run(() => tags([m.id], [t.id], false))"
          >
            {{ t.name }} ×
          </button>
          <select
            v-if="snapshot.tags.some((t) => !m.tags.includes(t.id))"
            aria-label="Add a tag"
            @change="
              (e) => {
                const id = Number(e.target.value)
                e.target.value = ''
                run(() => tags([m.id], [id], true))
              }
            "
          >
            <option value="">+ Tag</option>
            <option
              v-for="t in snapshot.tags.filter((t) => !m.tags.includes(t.id))"
              :value="t.id"
            >
              {{ t.name }}
            </option>
          </select>
        </div>
            </component>
            <component :is="cell" v-for="key in ['no','title','username','group_id']" :key="key" class="field-cell">
              <MaterialField :ref="el=>el?fieldRefs.set(m.id+':'+key,el):fieldRefs.delete(m.id+':'+key)" :item="m"
                :field="key" :label="fields[key]" :groups="snapshot.groups" :accounts="snapshot.accounts"
                @save="v=>saveInline(m.id,key,v)" @advance="dir=>advance(i,key,dir)"/>
            </component>
            <component :is="cell"><button @click="run(()=>removeOne(m.id))">Delete</button></component>
          </component>
        </component>
      </component>
    </div>
    <p v-if="!visible.length && !busy">No material</p>
    <div class="material-tools">
      <button :disabled="page <= 1" @click="page--">Back</button
      ><span>{{ page }} / {{ pages }} · Total {{ filtered.length }}</span
      ><button :disabled="page >= pages" @click="page++">Next</button
      ><label>Page <input type="number" min="1" :max="pages" :value="page" @change="e=>page=Math.max(1,Math.min(pages,Number(e.target.value)||1))" style="width:5em"></label><select v-model="size" aria-label="Rows per page">
        <option v-for="n in [10, 20, 30, 50, 100]" :value="n">
          {{ n }} page
        </option>
      </select>
    </div>
    <dialog
      ref="dialog"
      @close="resetDialog"
      @cancel="(e) => busy && e.preventDefault()"
    >
      <h2>{{ titles[action] || editTitles[action] }}</h2>
      <template v-if="action === 'manage'">
        <form @submit.prevent="run(() => editTag(null, newTag))">
          <input
            v-model="newTag"
            placeholder="Tag name"
            aria-label="New tag"
          /><button :disabled="busy || !newTag.trim()">Add a tag</button>
        </form>
        <div v-for="t in snapshot.tags" class="tag-edit">
          <input
            :value="t.name"
            :aria-label="'Tag name ' + t.name"
            @change="(e) => run(() => editTag(t.id, e.target.value))"
          /><button @click="run(() => editTag(t.id, null))">Delete tag</button>
        </div>
      </template>
      <template v-else-if="action === 'detail' && current">
        <video
          v-if="current.content_type === 0"
          :src="convertFileSrc(current.path)"
          controls
        ></video
        ><img
          v-else
          :src="convertFileSrc(current.path)"
          alt="View of material"
        />
        <p>
          {{ current.name }} ·
          {{ current.content_type === 0 ? 'Video' : 'Photo Photo' }} ·
          {{ current.create_time }}
        </p>
        <p>
          {{ current.title }} {{ current.username && '@' + current.username }}
        </p>
      </template>
      <template v-else-if="['import', 'addTags', 'removeTags'].includes(action)"
        ><label v-for="t in snapshot.tags" class="tag-choice"
          ><input type="checkbox" v-model="tagIds" :value="t.id" />{{
            t.name
          }}</label
        ></template
      >
      <select v-else-if="action === 'group_id'" v-model="value">
        <option value="0">No group</option>
        <option v-for="g in snapshot.groups" :value="String(g.id)">
          {{ g.name }}
        </option>
      </select>
      <input
        v-else-if="action in fields"
        v-model="value"
        :aria-label="fields[action]"
        :list="action === 'username' ? 'material-accounts' : undefined"
        :type="action === 'no' ? 'number' : 'text'"
        min="0"
      />
      <p v-else-if="action === 'used' && cleanup">
        The following materials are used throughout the library: {{ cleanup.count }}. Files:
        {{ cleanup.files }}size: {{ cleanup.bytes }} B.
      </p>
      <p v-else-if="action === 'all'">
        Material will be removed
        {{ group ? 'select group' : 'library' }}.
      </p>

      <p v-if="error" role="alert" class="error">{{ error }}</p>
      <div class="dialog-actions">
        <button :disabled="busy" @click="close">
          {{ ['manage', 'detail'].includes(action) ? 'Close' : 'Cancel' }}
        </button>
        <button
          v-if="!['manage', 'detail'].includes(action)"
          :disabled="
            busy || (action==='used' && !cleanup?.count) ||
            (['addTags', 'removeTags'].includes(action) && !tagIds.length)
          "
          @click="run(apply)"
        >
          {{
            action === 'import'
              ? 'Import'
              : ['all', 'used'].includes(action)
                ? 'Delete'
                : 'Apply'
          }}
        </button>
      </div>
    </dialog>
  </section>
</template>
<style scoped>
.materials {
  padding: 22px 28px;
  min-width: 0;
}
.material-heading,
.material-tools,
.dialog-actions,
.material-tags,
.tag-edit {
  display: flex;
  align-items: center;
  gap: 0.55rem;
  flex-wrap: wrap;
}
.material-heading {
  justify-content: space-between;
  margin-bottom: 16px;
}
.material-tools {
  margin: 12px 0;
}
.materials :is(input, select) {
  font: inherit;
  max-width: 100%;
}
.materials :is(select, input:not([type='checkbox'])) {
  border: 1px solid #bbc9c4;
  border-radius: 6px;
  padding: 6px;
}
.material-items.grid {
  padding: 0;
  grid-template-columns: repeat(auto-fill, minmax(215px, 1fr));
}
.material-items article {
  background: white;
  border: 1px solid #ced8d3;
  border-radius: 10px;
  padding: 12px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}
.thumbnail {
  padding: 0;
  width: 100%;
  background: #e8efeb;
  height: 135px;
  overflow: hidden;
}
.thumbnail :is(img, video) {
  width: 100%;
  height: 100%;
  object-fit: contain;
}
.file-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.field-cell {min-width:0}
.field-cell :deep(small){display:block;color:#53675d}
.field-cell :deep(.field-value){max-width:100%;padding:3px 6px;border:0;overflow:hidden;text-overflow:ellipsis}
.table .thumbnail {width:64px;height:55px}
.material-tags button {
  padding: 3px 6px;
}
.materials dialog {
  max-height: 85vh;
  overflow: auto;
  width: min(520px, 90vw);
}
.materials dialog :is(img, video) {
  display: block;
  width: 100%;
  max-height: 55vh;
  object-fit: contain;
}
.dialog-actions {
  justify-content: flex-end;
  margin-top: 16px;
}
.tag-edit,
.tag-choice {
  margin: 8px 0;
}
.tag-choice {
  display: block;
}
.material-items.grid {display:block}
.grid .collection>.rows {display:grid;grid-template-columns:repeat(auto-fill,minmax(215px,1fr));gap:15px}
.grid .rows article {display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr)}
.grid .rows article > :not(.field-cell){grid-column:1 / -1}
.material-items.table {overflow-x:auto}
.table table {width:100%;border-collapse:collapse;background:white}
.table th,.table td {padding:8px;border-bottom:1px solid #ced8d3;text-align:left;vertical-align:middle}
.table th {font-weight:600;color:#475e55}
.table .field-cell {min-width:72px}
.table .field-cell :deep(small){display:none}
.table .field-cell :deep(input){max-width:120px}
</style>
