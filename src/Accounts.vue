<script setup>
import ProfileStatistics from "./ProfileStatistics.vue"
import { targetApp } from './warmupPlatforms.js'
import { ref, computed, watch, onMounted, onBeforeUnmount, nextTick } from 'vue'
import { listen } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import {
  encodeAccounts,
  decodeAccounts,
  encodeAnalytics,
  decodeAnalytics,
} from './accountWorkbook'
const props = defineProps({ phones: Array })
const emit = defineEmits(['device'])
const rows = ref([]),
  query = ref(''),
  platform = ref(''),
  tag = ref(''),
  page = ref(1),
  size = ref(20)
const allFiltered = ref(false),
  selected = ref([]),
  anchor = ref(null),
  modal = ref(''),
  form = ref({}),
  input = ref(''),
  ids = ref([]),
  menu = ref(null)
const busy = ref(false),
  error = ref(''),
  mode = ref('overwrite'),
  report = ref(null),
  importProgress = ref(null)
const configuredPlatform=targetApp()
const supported=['tiktok','instagram','threads']
const platforms=configuredPlatform==='all'?supported.filter(p=>p!=='tiktok'||import.meta.env.VITE_TARGET_APP==='all'):[supported.includes(configuredPlatform)?configuredPlatform:'instagram']
const showPassword = ref(false),
  deviceSearch = ref('')
const deviceChoices = computed(() =>
  props.phones.filter((p) =>
    [String(indexFor(p.serial)), p.real_serial].some((s) =>
      s.toLowerCase().includes(deviceSearch.value.toLowerCase()),
    ),
  ),
)
const tags = computed(() =>
  [...new Set(rows.value.flatMap((a) => a.tags))].sort(),
)
const phoneFor = (id) =>
  props.phones.find((p) => p.serial === id || p.real_serial === id)
const indexFor = (id) => {
  const p = phoneFor(id)
  return p && (p.key || props.phones.indexOf(p) + 1)
}
function searchPattern(pattern) {
  let regex = ''
  for (const c of pattern.replace(/%+/g,'%').split(''))
    regex +=
      c === '%'
        ? '.*'
        : c === '_'
          ? '.'
          : '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0')
  return new RegExp(regex, 'is')
}
const search=ref('')
let searchTimer
watch(query,value=>{
  clearTimeout(searchTimer)
  searchTimer=setTimeout(()=>{search.value=value.trim().toLowerCase()},300)
})
const searchedPhone=computed(()=>/^\d+$/.test(search.value) && props.phones.find(p=>String(indexFor(p.serial))===search.value))
const filtered = computed(() => {
  const q = search.value
  const pattern=searchPattern(q)
  const byDevice = searchedPhone.value
  return rows.value.filter(
    (a) =>
      (!platform.value || platform.value === a.platform) &&
      (!tag.value || a.tags.includes(tag.value)) &&
      (byDevice
        ? phoneFor(a.device) === byDevice
        : [
            a.email,
            a.username,
            a.device,
            a.packagename,
            a.analytics?.nickname,
            ...a.tags,
          ].some((s) => pattern.test(s || '')) || String(a.id) === q),
  )
})
const pages = computed(() =>
  Math.max(1, Math.ceil(filtered.value.length / size.value)),
)
const visible = computed(() =>
  filtered.value.slice((page.value - 1) * size.value, page.value * size.value),
)
const allPage = computed(
  () =>
    visible.value.length > 0 &&
    visible.value.every((a) => selected.value.includes(a.id)),
)
function clear() {
  allFiltered.value = false
  selected.value = []
  anchor.value = null
  menu.value = null
}
watch([search, tag, platform, size], () => {
  page.value = 1
  clear()
})
watch(page, clear)
async function reload() {
  rows.value = await invoke('accounts_list')
  page.value = Math.min(page.value, pages.value)
}
async function run(fn) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    await fn()
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}
function toggle(a, i, e) {
  allFiltered.value = false
  const add = !selected.value.includes(a.id),
    next = new Set(
      selected.value.length > visible.value.length
        ? visible.value.map((row) => row.id)
        : selected.value,
    )
  const range =
    e.shiftKey && anchor.value !== null
      ? visible.value.slice(
          Math.min(anchor.value, i),
          Math.max(anchor.value, i) + 1,
        )
      : [a]
  for (const r of range) add ? next.add(r.id) : next.delete(r.id)
  selected.value = [...next]
  anchor.value = i
}
function selectPage() {
  allFiltered.value = false
  selected.value = allPage.value ? [] : visible.value.map((a) => a.id)
}
function edit(a) {
  ids.value=a?[a.id]:[]
  input.value=''
  error.value=''
  showPassword.value = false
  deviceSearch.value = ''
  form.value = a
    ? { ...a }
    : {
        username: '',
        pwd: '',
        email: '',
        device: null,
        platform: platforms[0],
        packagename: '',
        logined: 0,
        status: 0,
      }
  modal.value = 'edit'
  menu.value = null
}
function open(kind, targets) {
  modal.value = kind
  ids.value = [...targets]
  input.value = ''
  menu.value = null
}
async function change(action, targets, value = '') {
  await invoke('accounts_change', { action, ids: targets, value })
  await reload()
}
async function resolveIds(targets) {
  if (!allFiltered.value || targets !== selected.value) return [...targets]
  await reload()
  return filtered.value.map((a) => a.id)
}
function manageSelected() {
  run(async () => open('tags', await resolveIds(selected.value)))
}
function bulk(action, targets) {
  if (action === 'delete' || action === 'clear_tags')
    return run(async () => open(action, await resolveIds(targets)))
  run(async () => {
    await change(action, await resolveIds(targets))
    clear()
  })
}
function tagCount(t) {
  return rows.value.filter(
    (a) => ids.value.includes(a.id) && a.tags.includes(t),
  ).length
}
function setTag(t, add = false) {
  if (!t.trim()) return
  run(async () => {
    await change(
      !add && tagCount(t) === ids.value.length ? 'tag_remove' : 'tag_add',
      ids.value,
      t.trim(),
    )
    input.value = ''
  })
}
const aliasAccount = computed(() =>
  rows.value.find((a) => a.id === ids.value[0]),
)
const analyticsQuery = ref(''),
  analyticsPage = ref(1),
  analyticsSize = ref(20),
  analyticsMessage = ref('')
const metrics = [
  ['nickname', 'Display name'],
  ['followers', 'Followers'],
  ['following', 'Following'],
  ['hearts', 'Likes'],
  ['videos', 'Video'],
  ['friends', 'Friends'],
  ['userId', 'ID'],
  ['createdAt', 'Created'],
]
const analyticsRows = computed(() =>
  rows.value.filter((a) =>
    [
      a.username,
      a.email,
      a.packagename,
      a.device,
      a.analytics?.nickname,
      ...a.tags,
    ].some((s) =>
      s?.toLowerCase().includes(analyticsQuery.value.toLowerCase()),
    ),
  ),
)
const analyticsPages = computed(() =>
  Math.max(1, Math.ceil(analyticsRows.value.length / analyticsSize.value)),
)
watch([analyticsQuery, analyticsSize], () => (analyticsPage.value = 1))
function loadSnapshot() {
  run(async () => {
    const bytes = await invoke('accounts_pick_workbook')
    if (!bytes) return
    const records = await decodeAnalytics(bytes)
    const count = await invoke('analytics_import', { records })
    analyticsMessage.value =
      'Lines loaded: ' + count + ' of ' + records.length
    await reload()
  })
}
function exportAnalytics() {
  run(async () => {
    analyticsMessage.value = await invoke('analytics_export', {
      bytes: await encodeAnalytics(
        rows.value.map((a) => ({ username: a.username, ...a.analytics })),
      ),
    })
  })
}
function profile(a) {
  run(() =>
    invoke('account_profile', {
      platform: a.platform,
      username: a.username || '',
    }),
  )
}
const menuPosition=ref({})
function context(a,event) {
  const x=event?.clientX??20, y=event?.clientY??20
  menuPosition.value={left:Math.max(4,Math.min(x,window.innerWidth-220))+'px',top:Math.max(4,Math.min(y,window.innerHeight-330))+'px'}
  if (!selected.value.includes(a.id)) {
    clear()
    selected.value = [a.id]
  }
  menu.value = a
}
function keys(e) {
  if (modal.value || /INPUT|TEXTAREA|SELECT/.test(e.target.tagName)) return
  if (e.key === 'Escape') menu.value = null
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
    e.preventDefault()
    allFiltered.value = false
    selected.value = visible.value.map((a) => a.id)
  }
  if (e.key === 'Delete' && selected.value.length)
    bulk('delete', selected.value)
}
function validateName() {
  const name=(form.value.username || '').trim().replace(/^@+/,'').toLowerCase()
  const duplicate=rows.value.some(a=>a.id!==form.value.id && a.platform===form.value.platform && a.username?.toLowerCase()===name)
  error.value=!name?'Enter the username':duplicate?'This account already exists on this platform':''
  return !error.value
}
function save() {
  if(!validateName())return
  run(async () => {
    await invoke('account_save', { account: form.value })
    await reload()
    modal.value = ''
    clear()
  })
}
function importFile() {
  run(async () => {
    const bytes = await invoke('accounts_pick_workbook')
    if (!bytes) {
      modal.value = ''
      return
    }
    const records = await decodeAccounts(bytes)
    importProgress.value = { current: 0, total: records.length }
    const stop = await listen(
      'account_import_progress',
      (e) => (importProgress.value = e.payload),
    )
    try {
      report.value = await invoke('accounts_import', {
        rows: records,
        mode: mode.value,
        defaultPlatform:platforms[0],
      })
    } finally {
      stop()
      importProgress.value = null
    }
    modal.value = 'report'
    await reload()
    clear()
  })
}
function exportFile() {
  run(async () => {
    const token=await invoke('accounts_export_destination')
    if(!token)return
    const records=await invoke('accounts_list')
    await invoke('accounts_save_workbook', {
      token,bytes: await encodeAccounts(records, indexFor),
    })
  })
}
const accountDialog = ref(null)
let dialogOpener
watch(modal, async (value, previous) => {
  if (!previous && value) dialogOpener = document.activeElement
  await nextTick()
  if (!value) {
    dialogOpener?.focus()
    error.value = ''
    dialogOpener = null
    return
  }
  if (accountDialog.value) {
    const target = accountDialog.value.querySelector('[data-dialog-initial]') || accountDialog.value
    target.focus()
  }
})
function trapAccountFocus(event) {
  const panel = accountDialog.value
  const controls = [...panel.querySelectorAll('button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), a[href], [tabindex="0"]')]
    .filter(element => element.getClientRects().length)
  const first = controls[0], last = controls.at(-1), active = document.activeElement
  if (!first) { event.preventDefault(); return }
  if (event.shiftKey && (active === first || active === panel)) {
    event.preventDefault()
    last.focus()
  } else if (!event.shiftKey && active === last) {
    event.preventDefault()
    first.focus()
  }
}

onMounted(() => {
  run(reload)
  window.addEventListener('keydown', keys)
})
onBeforeUnmount(() => {clearTimeout(searchTimer);window.removeEventListener('keydown',keys)})
</script>
<template>
  <section class="accounts">
    <h1>Accounts</h1>
    <div class="controls">
      <button @click="edit()">Add account</button
      ><button @click="modal = 'import'">Import</button
      ><button @click="exportFile">Export</button
      ><button @click="modal = 'analytics'">Analytics</button>
    </div>
    <div class="controls">
      <input
        v-model="query"
        aria-label="Search"
        @keydown.esc="query=''"
        placeholder="Search accounts"
      /><select
        v-if="platforms.length > 1"
        v-model="platform"
        aria-label="Platform"
      >
        <option value="">All platforms</option>
        <option v-for="p in platforms" :key="p">{{ p }}</option></select
      ><select v-model="tag" aria-label="Tag">
        <option value="">All tags</option>
        <option v-for="t in tags" :key="t" :value="t">
          {{ t }} ({{ rows.filter((a) => a.tags.includes(t)).length }})
        </option></select
      ><button
        @click="
          platform = ''; tag = ''
        "
      >
        Reset</button
      ><button :disabled="!tags.length" @click="bulk('clear_tags', [])">
        Delete all tags</button
      ><button
        @click="
          clear(); run(reload)
        "
      >
        Refresh
      </button>
    </div>
    <p v-if="searchedPhone && !modal">Device {{search}} · {{searchedPhone.real_serial}}</p>
    <p v-if="error" role="alert">{{ error }}</p>
    <div v-if="selected.length" class="controls">
      <b>Selected {{ selected.length }}</b
      ><button
        v-if="allPage && !allFiltered && visible.length < filtered.length"
        @click="
          allFiltered = true; selected = filtered.map((a) => a.id)
        "
      >
        Choose all ({{ filtered.length }})</button
      ><button @click="bulk('enable', selected)">Enable</button
      ><button @click="bulk('disable', selected)">Disable</button
      ><button @click="manageSelected()">Tags</button
      ><button @click="bulk('delete', selected)">Delete</button
      ><button @click="clear">Clear selection</button>
    </div>
    <div class="scroll">
      <table>
        <thead>
          <tr>
            <th>
              <input
                type="checkbox"
                aria-label="Select this page"
                :indeterminate="selected.length > 0 && !allPage"
                :checked="allPage"
                @change="selectPage"
              />
            </th>
            <th>No.</th>
            <th>Username</th>
            <th v-if="platforms.length > 1">Platform</th>
            <th>Package</th>
            <th>Device</th>
            <th>Sign-in</th>
            <th>Status</th>
            <th>Tags</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          <tr
            v-for="(a, i) in visible"
            :key="a.id"
            @contextmenu.prevent="context(a,$event)"
          >
            <td>
              <input
                type="checkbox"
                :aria-label="'Select ' + a.username"
                :checked="selected.includes(a.id)"
                @click="toggle(a, i, $event)"
              />
            </td>
            <td>{{ (page - 1) * size + i + 1 }}</td>
            <td>
              <button @click="profile(a)">{{ a.username }}</button>
            </td>
            <td v-if="platforms.length > 1">{{ a.platform }}</td>
            <td>{{ a.packagename || 'Default' }}</td>
            <td>
              <button
                v-if="phoneFor(a.device)"
                @click="emit('device', phoneFor(a.device))"
              >
                {{ indexFor(a.device) }}</button
              ><span v-else>offline</span>
              <small v-if="a.matched_android_user!=null"> · Android {{a.matched_android_user}}</small>
            </td>
            <td>
              <button @click="bulk('login', [a.id])">
                {{ a.logined === 1 ? 'Completed' : 'No' }}
              </button>
            </td>
            <td>
              <button @click="bulk(a.status ? 'enable' : 'disable', [a.id])">
                {{ a.status ? 'Disabled' : 'Enabled' }}
              </button>
            </td>
            <td>
              <span v-for="t in a.tags" :key="t"
                ><button @click="tag = t">{{ t }}</button
                ><button
                  :aria-label="'Delete tag ' + t"
                  @click="run(() => change('tag_remove', [a.id], t))"
                >
                  ×
                </button></span
              ><button @click="open('tags', [a.id])">Tags</button>
            </td>
            <td>
              <button @click="edit(a)">Change</button
              ><button @click="context(a,$event)">More</button>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
    <p v-if="!visible.length && !busy" role="status">{{rows.length ? 'No accounts match these filters.' : 'No accounts yet. Add one or import an XLSX file.'}}</p>
    <div class="controls">
      <button aria-label="Previous page" :disabled="page <= 1" @click="page--">Back</button
      ><span><input aria-label="Page number" type="number" :value="page" min="1" :max="pages" @change="page=Math.max(1,Math.min(pages,Number($event.target.value)||1))"> / {{ pages }} · Total {{ filtered.length }}</span
      ><button :disabled="page >= pages" @click="page++">Next</button
      ><select aria-label="Rows per page" v-model.number="size">
        <option v-for="n in [10, 20, 30, 50, 100]" :key="n">{{ n }}</option>
      </select>
    </div>
    <div v-if="menu" class="row-menu" :style="menuPosition" role="menu">
      <template v-if="selected.length === 1"
        ><button @click="edit(menu)">Change</button
        ><button
          @click="
            run(() => invoke('write_clipboard', { text: menu.username || '' }))
          "
        >
          Copy username</button
        ><button @click="profile(menu)">Open profile</button
        ><button
          v-if="menu.platform === 'tiktok'"
          @click="open('aliases', selected)"
        >
          Alternate usernames
        </button></template
      ><button @click="manageSelected()">Tags</button
      ><button @click="bulk('enable', selected)">Enable</button
      ><button @click="bulk('disable', selected)">Disable</button
      ><button @click="bulk('delete', selected)">Delete</button
      ><button @click="menu = null">Close</button>
    </div>
    <div v-if="modal" class="overlay" @keydown.esc="modal = ''" @keydown.tab="trapAccountFocus">
      <div ref="accountDialog" role="dialog" aria-modal="true" aria-labelledby="accounts-dialog-title" tabindex="-1" class="panel">
        <form v-if="modal === 'edit'" @submit.prevent="save">
          <h2 id="accounts-dialog-title">{{ form.id ? 'Edit account' : 'Add account' }}</h2>
          <label
            >Username<input v-model="form.username" data-dialog-initial @blur="validateName" required /></label
          ><label>Email<input type="email" v-model="form.email" /></label
          ><label
            >Password<input
              :type="showPassword ? 'text' : 'password'"
              v-model="form.pwd"
              autocomplete="off"
            /><button type="button" @click="showPassword = !showPassword">
              {{ showPassword ? 'Hide password' : 'Show password' }}
            </button></label
          ><label v-if="platforms.length > 1"
            >Platform<select v-model="form.platform" :disabled="!!form.id">
              <option
                v-for="p in [...new Set([...platforms, form.platform])]"
                :key="p" :value="p"
              >
                {{ p === 'instagram' ? 'Instagram' : p === 'threads' ? 'Threads' : p === 'tiktok' ? 'TikTok' : p }}
              </option>
            </select></label
          ><input
            v-if="phones.length > 8"
            v-model="deviceSearch"
            placeholder="Searching device"
          /><label
            >Device<select v-model="form.device">
              <option :value="null">No device</option>
              <option
                v-if="form.device && !phoneFor(form.device)"
                :value="form.device"
              >
                {{ form.device }} · offline
              </option>
              <option
                v-for="p in deviceChoices"
                :key="p.serial"
                :value="p.real_serial"
              >
                {{ indexFor(p.serial) }} · {{ p.serial }}
              </option>
            </select></label
          ><label
            >Package name<input v-model="form.packagename" /><button
              type="button"
              :disabled="!phoneFor(form.device)"
              @click="
                run(async () => {
                  form.packagename = await invoke('account_current_package', {
                    serial: phoneFor(form.device).serial,
                  })
                })
              "
            >
              Detect on device
            </button></label
          ><label
            ><input
              v-model="form.logined"
              type="checkbox"
              :true-value="1"
              :false-value="0"
            />
            Signed in</label
          ><label
            ><input
              v-model="form.status"
              type="checkbox"
              :true-value="0"
              :false-value="1"
            />
            Enabled</label
          ><button :disabled="busy">Save</button>
        </form>
        <template v-if="modal === 'tags'"
          ><h2 id="accounts-dialog-title">Account tags</h2>
          <form @submit.prevent="setTag(input, true)">
            <input v-model="input" placeholder="Tag name" /><button
              :disabled="!input.trim()"
            >
              Add
            </button>
          </form>
          <button
            v-for="t in tags.filter((t) =>
              t.toLowerCase().includes(input.toLowerCase()),
            )"
            :key="t"
            @click="setTag(t)"
          >
            {{ tagCount(t) === ids.length ? '☑' : tagCount(t) ? '◩' : '☐' }}
            {{ t }}
          </button></template
        >
        <template v-if="modal === 'aliases' || (modal==='edit' && form.id && form.platform==='tiktok')"
          ><h2 :id="modal === 'aliases' ? 'accounts-dialog-title' : undefined">Alternate usernames</h2>
          <form
            @submit.prevent="
              run(async () => {
                await change(
                  'alias_add',
                  ids,
                  input.trim().replace(/^@/, '').toLowerCase(),
                )
                input = ''
              })
            "
          >
            <input v-model="input" /><button :disabled="!input.trim().replace(/^@/,'')">
              Add
            </button>
          </form>
          <button
            v-for="n in aliasAccount?.aliases"
            :key="n"
            @click="run(() => change('alias_remove', ids, n))"
          >
            {{ n }} ×
          </button></template
        >
        <template v-if="modal === 'delete' || modal === 'clear_tags'"
          ><h2 id="accounts-dialog-title">
            {{
              modal === 'delete'
                ? (ids.length===1 ? 'Delete account '+(aliasAccount?.username || aliasAccount?.email || ids[0])+'?' : 'Delete selected accounts (' + ids.length + ')?')
                : 'Delete tags from all accounts?'
            }}
          </h2>
          <button
            :disabled="busy"
            @click="
              run(async () => {
                await change(modal, ids)
                if (modal === 'clear_tags') tag = ''
                clear()
                modal = ''
              })
            "
          >
            Confirm removal
          </button></template
        >
        <template v-if="modal === 'import'"
          ><h2 id="accounts-dialog-title">Import Excel</h2>
          <p v-if="importProgress">
            Processed {{ importProgress.current }} of
            {{ importProgress.total }}
          </p>
          <label
            ><input type="radio" value="overwrite" v-model="mode" /> Update existing</label
          ><label
            ><input type="radio" value="incremental" v-model="mode" /> Only new ones</label
          ><button :disabled="busy" @click="importFile">
            Select XLSX
          </button></template
        >
        <template v-if="modal === 'analytics'"
          ><h2 id="accounts-dialog-title">Account analytics</h2>
          <ProfileStatistics :accounts="rows" :phones="phones" :initial="selected" />
          <h3>XLSX snapshot</h3>
          <button @click="loadSnapshot">Import XLSX snapshot</button>
          <p>
            Accounts {{ rows.length }} · Followers
            {{ rows.reduce((n, a) => n + (a.analytics?.followers || 0), 0) }} • Video
            {{ rows.reduce((n, a) => n + (a.analytics?.videos || 0), 0) }} · I like it
            {{ rows.reduce((n, a) => n + (a.analytics?.hearts || 0), 0) }}
          </p>
          <div class="controls">
            <input
              v-model="analyticsQuery"
              placeholder="Search in analytics"
            /><button @click="exportAnalytics">XLSX exports</button
            ><button @click="modal = 'clear_analytics'">
              Clear the XLSX image
            </button>
          </div>
          <p role="status">{{ analyticsMessage }}</p>
          <div class="scroll">
            <table>
              <thead>
                <tr>
                  <th>Account</th>
                  <th v-for="[k, label] in metrics" :key="k">{{ label }}</th>
                </tr>
              </thead>
              <tbody>
                <tr
                  v-for="a in analyticsRows.slice(
                    (analyticsPage - 1) * analyticsSize,
                    analyticsPage * analyticsSize,
                  )"
                  :key="a.id"
                >
                  <td>
                    <button @click="profile(a)">{{ a.username }}</button>
                  </td>
                  <td v-for="[k] in metrics" :key="k">
                    {{ a.analytics?.[k] ?? '—' }}
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <div class="controls">
            <button :disabled="analyticsPage === 1" @click="analyticsPage--">
              Back</button
            >{{ analyticsPage }} / {{ analyticsPages
            }}<button
              :disabled="analyticsPage >= analyticsPages"
              @click="analyticsPage++"
            >
              Next</button
            ><select v-model.number="analyticsSize">
              <option v-for="n in [10, 20, 30, 50, 100]" :key="n">
                {{ n }}
              </option>
            </select>
          </div></template
        >
        <template v-if="modal === 'clear_analytics'"
          ><h2 id="accounts-dialog-title">Clear the imported XLSX snapshot?</h2>
          <button
            @click="
              run(async () => {
                await change('clear_analytics', [])
                modal = 'analytics'
              })
            "
          >
            Clear
          </button></template
        >
        <template v-if="modal === 'report'"
          ><h2 id="accounts-dialog-title">Import results</h2>
          <p>
            Added {{ report.added }} • Updated {{ report.updated }} · Skipped {{ report.skipped }} · Errors {{ report.failed.length }}
          </p>
          <p v-for="s in report.failed" :key="s">{{ s }}</p></template
        >
        <p v-if="error" role="alert">{{ error }}</p>
        <button type="button" :disabled="busy" @click="modal = ''">
          Close
        </button>
      </div>
    </div>
  </section>
</template>
<style scoped>
.row-menu{position:fixed;z-index:6;display:grid;width:210px;gap:2px;padding:6px;background:Canvas;border:1px solid #bdc8c1;box-shadow:0 6px 24px #17212422;border-radius:8px}
.row-menu button{text-align:left}
input[type=number]{width:4em}

.accounts {
  padding: 1.2rem;
}
.controls {
  display: flex;
  gap: 0.55rem;
  align-items: center;
  flex-wrap: wrap;
  margin: 0.8rem 0;
}
.scroll {
  overflow: auto;
}
table {
  border-collapse: collapse;
  width: 100%;
  text-align: left;
}
td,
th {
  padding: 0.55rem;
  border-bottom: 1px solid #6665;
}
th {
  font-size: 0.82rem;
}
.overlay {
  position: fixed;
  inset: 0;
  background: #0009;
  display: grid;
  place-items: center;
  z-index: 12;
}
.panel {
  background: Canvas;
  color: CanvasText;
  min-width: min(320px, 90vw);
  max-width: 96vw;
  max-height: 85vh;
  overflow: auto;
  padding: 1.4rem;
  border-radius: 0.65rem;
}
.panel label {
  display: block;
  margin: 0.6rem 0;
}
.panel label > input:not([type='checkbox']):not([type='radio']),
.panel select {
  display: block;
  width: 100%;
}
.panel button {
  margin: 0.25rem;
}
p[role='alert'] {
  color: #db5454;
}
</style>
