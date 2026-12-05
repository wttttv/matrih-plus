<script setup>
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

const props = defineProps({ phones: { type: Array, default: () => [] } })
const tabs = [['profiles', 'Profiles'], ['inbox', 'Dialogues'], ['runs', 'Rounds']]
const platforms = [['instagram', 'Instagram'], ['threads', 'Threads']]
const days = ['pn', 'Watt', 'Sir', 'Wh', 'Pt', 'SB', 's']
const actions = [['reply', 'Response template'], ['ai', 'The model\'s response'], ['handoff', 'Transmit it to the operator'], ['ignore', 'Let go']]
const labels = {
  auto: 'Automatic', human: 'Operator', done: 'Completed', ignored: 'Missed',
  draft: 'draft', pending: 'Queued', reserved: 'Prepared', sending: 'Departing',
  sent: 'Sent', failed: 'Failed', uncertain: 'Outcome unconfirmed',
  ok: 'Completed', no_unread: 'No new messages', stopped: 'Stopped',
  paused: 'Suspended', skipped_busy: 'Device occupied',
  dm: 'Personal communications', comment: 'Comments'
}
const tab = ref('profiles'), state = ref({ paused: false, waiting: 0 }), profiles = ref([]), groups = ref([])
const runs = ref([]), runProfile = ref(null), desk = ref({ data: [], total: 0, page: 1 }), detail = ref(null)
const filters = ref({ status: '', channel: '', platform: '', account: '', profile_id: null, search: '', page: 1 })
const form = ref(null), original = ref(null), test = ref({ channel: 'dm', text: '', peer_username: '', has_media: false }), answer = ref(null)
const notice = ref(''), error = ref(''), busy = ref(false), note = ref(''), reply = ref('')
const confirmation = ref(null), conflicts = ref([]), clearWithProfile = ref(false)
const lastPage = computed(() => Math.max(1, Math.ceil(desk.value.total / 30)))
const selected = computed(() => detail.value?.conversation?.id)
let unsubscribe, alive = true, generation = 0, detailVersion = 0, conflictsVersion = 0, timer

const copy = value => JSON.parse(JSON.stringify(value))
const display = key => labels[key] || key
const platformName = key => platforms.find(([value]) => value === key)?.[1] || key
const time = epoch => epoch ? new Date(epoch * 1000).toLocaleString('en-US') : '—'
const lines = value => value.split(/\r?\n/).map(s => s.trim()).filter(Boolean)
const ruleDefaults = () => ({
  name: '', enabled: true, triggers: [], match_mode: 'contains', dm: true, comment: true,
  action: 'reply', dm_replies: [], comment_replies: [], comment_dm_followup: false, soothe_on_handoff: true
})
const presets = [
  { name: 'Shop', rules: [
    { name: 'Price and availability', triggers: ['price', 'how much', 'available'], dm_replies: ['What kind of product are you interested in?'], comment_replies: ['Please specify the name of the product.'] },
    { name: 'Order or refund', triggers: ['order', 'return', 'payment'], action: 'handoff' }
  ] },
  { name: 'Enrollment for a service', rules: [
    { name: 'Recording', triggers: ['sign up', 'record', 'freely'], dm_replies: ['What day are you comfortable booking?'], comment_replies: ['Please tell me which day is right for you.'] },
    { name: 'Cancellation and deferral', triggers: ['move on', 'cancel out'], action: 'handoff' }
  ] },
  { name: 'Greetings and thanks', rules: [
    { name: 'Greeting', triggers: ['hello', 'hello', 'good-day'], dm_replies: ['Hello, sir. {username}Can I help you?'], comment_replies: ['Hello, {username}!'] },
    { name: 'Gratitude', triggers: ['thanks', 'thank you'], dm_replies: ['Please, {username}!'], comment_replies: ['Happy to help!'] }
  ] }
]
const devices = computed(() => {
  const options = new Map()
  for (const phone of props.phones) {
    const id = phone.real_serial || phone.serial
    if (id) options.set(id, phone.key ? `#${phone.key} · ${id}` : id)
  }
  for (const id of form.value?.scope.serials || []) if (!options.has(id)) options.set(id, id)
  return [...options]
})

async function refresh() {
  const mine = ++generation, view = tab.value
  try {
    const [nextState, list, result] = await Promise.all([
      invoke('ar_state'), invoke('ar_list_profiles'),
      view === 'inbox' ? invoke('ar_desk', { filters: copy(filters.value) }) :
        view === 'runs' ? invoke('ar_runs', { id: runProfile.value }) : Promise.resolve(null)
    ])
    if (!alive || mine !== generation) return
    state.value = nextState
    profiles.value = list
    if (view === 'inbox') {
      desk.value = result
      if (selected.value) await readDetail(selected.value, true)
    }
    if (view === 'runs') runs.value = result
  } catch (err) {
    if (alive && mine === generation) error.value = String(err)
  }
}

async function perform(fn) {
  if (busy.value) return
  busy.value = true
  notice.value = ''
  error.value = ''
  try { await fn() } catch (err) { if (alive) error.value = String(err) }
  finally { busy.value = false }
}

async function edit(profile, preset = null) {
  await perform(async () => {
    const defaults = await invoke('ar_default_config')
    if (!alive) return
    const draft = profile ? copy(profile) : {
      id: null, name: preset?.name || '', enabled: false, dry_run: true, platforms: platforms.map(([key]) => key),
      scope: { mode: 'groups', serials: [], group_ids: [], all_accounts: true }, config: {}
    }
    if (draft.config.version > defaults.version) throw new Error('The profile is created by a newer version of the application.')
    const old = draft.config
    draft.config = { ...defaults, ...old }
    for (const field of ['dm', 'comment', 'ai', 'fallback', 'handoff', 'pacing', 'limits']) {
      draft.config[field] = { ...defaults[field], ...old[field] }
    }
    draft.config.pacing.reply_delay = { ...defaults.pacing.reply_delay, ...old.pacing?.reply_delay }
    draft.config.rules = (preset?.rules || draft.config.rules).map(rule => ({ ...ruleDefaults(), ...rule }))
    original.value = JSON.stringify(draft)
    form.value = draft
    answer.value = null
  })
}

function requestCloseEdit() {
  if (busy.value) return
  if (original.value === JSON.stringify(form.value)) {
    form.value = null
    return
  }
  ask('Close without saving?', 'Changes made to the settings will be lost.', 'Close without saving', () => {
    form.value = null
  })
}

async function save() {
  await perform(async () => {
    await invoke('ar_save_profile', { profile: copy(form.value) })
    form.value = null
    notice.value = 'Profile saved.'
    await refresh()
  })
}

function moveRule(i, step) {
  const rules = form.value.config.rules
  if (rules[i + step]) rules.splice(i + step, 0, rules.splice(i, 1)[0])
}

async function testRule(useAi) {
  await perform(async () => {
    const input = { ...test.value, sender_username: '', context: [] }
    answer.value = await invoke('ar_test', { config: copy(form.value.config), input, useAi })
  })
}

function ask(title, text, label, action) { confirmation.value = { title, text, label, action } }
async function confirmAction() {
  const action = confirmation.value?.action
  confirmation.value = null
  if (action) await perform(action)
}
function updateProfile(profile, changes) {
  return invoke('ar_update_profile', { id: profile.id, enabled: null, dryRun: null, ...changes }).then(refresh)
}
function updateMode(profile) {
  if (!profile.dry_run) return perform(() => updateProfile(profile, { dryRun: true }))
  ask('Turn on the delivery?', 'New, relevant messages can get an answer. The drafts saved will be history.', 'Enable the delivery', () => updateProfile(profile, { dryRun: false }))
}
function removeProfile(profile) {
  clearWithProfile.value = false
  ask('Delete the profile?', `The profile settings will be removed${profile.name}Dialogues can be saved.`, 'Delete profile', async () => {
    await invoke('ar_delete_profile', { id: profile.id, withConversations: clearWithProfile.value })
    await refresh()
  })
  confirmation.value.deleteProfile = true
}

async function readDetail(id, preserve = false) {
  const mine = ++detailVersion
  const data = await invoke('ar_detail', { id })
  if (!alive || mine !== detailVersion) return
  if (!preserve || (detail.value && note.value === detail.value.conversation.note)) note.value = data.conversation.note
  if (!preserve) reply.value = ''
  detail.value = data
}

function closeDetail() {
  detailVersion += 1
  detail.value = null
}

async function updateConversation(status = null, newNote = null) {
  await perform(async () => {
    await invoke('ar_set_conversation', { id: selected.value, status, note: newNote })
    await refresh()
  })
}

function clearDesk() {
  const selection = copy(filters.value)
  ask('Clear the story?', 'Current filter dialogs will be deleted, and unconfirmed submission responses will remain.', 'Clear', async () => {
    const count = await invoke('ar_clear', { filters: selection })
    closeDetail()
    notice.value = `Deleted dialog: ${count}.`
    await refresh()
  })
}

function reconcile(message, wasSent) {
  ask('Record the result of the delivery?', wasSent
    ? 'Confirm that you see this answer in the app.'
    : 'Confirm that this answer is missing from the app. The recording will remain in history.',
    wasSent ? 'Respondent sent' : 'No response', async () => {
      await invoke('ar_reconcile', { id: message.id, wasSent })
      await refresh()
    })
}

function setFilter() {
  filters.value.page = 1
  closeDetail()
  clearTimeout(timer)
  timer = setTimeout(refresh, 180)
}

watch(tab, () => { closeDetail(); refresh() })
watch(() => form.value && JSON.stringify([form.value.id, form.value.platforms, form.value.scope]), async () => {
  const mine = ++conflictsVersion
  conflicts.value = []
  const profile = form.value
  if (!profile?.platforms.length || !profile.scope[profile.scope.mode === 'devices' ? 'serials' : 'group_ids'].length) return
  try {
    const names = await invoke('ar_conflicts', { profile: copy(profile) })
    if (alive && mine === conflictsVersion) conflicts.value = names || []
  } catch (err) {
    if (alive && mine === conflictsVersion) error.value = String(err)
  }
})
onMounted(async () => {
  refresh()
  try {
    groups.value = await invoke('material_groups')
    const off = await listen('auto_reply_changed', () => { if (alive) refresh() })
    if (!alive) off()
    else unsubscribe = off
  } catch (err) { if (alive) error.value = String(err) }
})
onUnmounted(() => { alive = false; unsubscribe?.(); clearTimeout(timer) })
</script>

<template>
  <section class="auto-reply" aria-label="Auto-replies">
    <div class="ar-head">
      <div><h1>Auto-replies</h1><p>{{ state.waiting }} dialog</p></div>
      <button :disabled="busy" @click="perform(() => invoke('ar_set_paused', { paused: !state.paused }).then(refresh))">
        {{ state.paused ? 'Resume auto-response' : 'Suspend auto-response' }}
      </button>
    </div>
    <p v-if="error" role="alert" class="ar-error">{{ error }}</p>
    <p v-if="notice" role="status">{{ notice }}</p>
    <div class="ar-bar" aria-label="Auto-response sections">
      <button v-for="[key, title] in tabs" :key="key" :aria-pressed="tab === key" @click="tab = key">{{ title }}</button>
    </div>

    <template v-if="tab === 'profiles'">
      <div class="ar-bar">
        <button :disabled="busy" @click="edit(null)">New profile</button>
        <details><summary>Create from a template</summary>
          <div class="ar-bar"><button v-for="preset in presets" :key="preset.name" :disabled="busy" @click="edit(null, preset)">{{ preset.name }}</button></div>
        </details>
      </div>
      <p v-if="!profiles.length">No profiles yet.</p>
      <article v-for="profile in profiles" :key="profile.id" class="ar-card ar-profile">
        <div><h2>{{ profile.name }}</h2><p>{{ profile.platforms.map(platformName).join(' · ') }} · {{ profile.dry_run ? 'Drafts' : 'Shipping is on' }}</p></div>
        <div class="ar-bar">
          <button :disabled="busy" @click="perform(() => updateProfile(profile, { enabled: !profile.enabled }))">{{ profile.enabled ? 'Turn it off' : 'Enable' }}</button>
          <button :disabled="busy || state.paused || !profile.enabled" @click="perform(async () => { const count = await invoke('ar_run_now', { id: profile.id }); notice = `Rounds delivered: ${count}.`; await refresh() })">Launch the round</button>
          <button :disabled="busy" @click="updateMode(profile)">{{ profile.dry_run ? 'Allow delivery…' : 'Leave drafts out' }}</button>
          <button :disabled="busy" @click="edit(profile)">Change</button>
          <button :disabled="busy" @click="removeProfile(profile)">Delete…</button>
        </div>
      </article>
    </template>

    <template v-else-if="tab === 'inbox'">
      <div class="ar-bar">
        <label>Search <input v-model="filters.search" type="search" @input="setFilter"></label>
        <label>Platform <select v-model="filters.platform" @change="setFilter"><option value="">All</option><option v-for="[key, name] in platforms" :key="key" :value="key">{{ name }}</option></select></label>
        <label>Canal <select v-model="filters.channel" @change="setFilter"><option value="">All</option><option value="dm">Personal communications</option><option value="comment">Comments</option></select></label>
        <label>Status <select v-model="filters.status" @change="setFilter"><option value="">All</option><option v-for="key in ['auto','human','done','ignored','failed','draft']" :key="key" :value="key">{{ display(key) }}</option></select></label>
        <label>Profile <select v-model="filters.profile_id" @change="setFilter"><option :value="null">All</option><option v-for="profile in profiles" :key="profile.id" :value="profile.id">{{ profile.name }}</option></select></label>
        <label>Account <input v-model.trim="filters.account" placeholder="Account name" @input="setFilter"></label>
        <button :disabled="busy || !desk.total" @click="clearDesk">Clear the story…</button>
      </div>
      <div class="ar-columns" :class="{ 'ar-split': detail }">
        <div>
          <p v-if="!desk.data.length">There is no dialogue on these filters.</p>
          <button v-for="row in desk.data" :key="row.id" class="ar-card ar-conversation" :aria-pressed="row.id === selected" @click="perform(() => readDetail(row.id))">
            <strong>@{{ row.peer }}</strong>
            <span>{{ platformName(row.platform) }} · {{ display(row.channel) }} · {{ display(row.status) }} · @{{ row.account }}</span>
            <small>{{ time(row.updated) }}</small>
          </button>
          <div v-if="lastPage > 1" class="ar-bar">
            <button :disabled="desk.page === 1" @click="filters.page = desk.page - 1; refresh()">Back</button>
            <span>{{ desk.page }} / {{ lastPage }}</span>
            <button :disabled="desk.page === lastPage" @click="filters.page = desk.page + 1; refresh()">Next</button>
          </div>
        </div>
        <article v-if="detail" class="ar-card">
          <div class="ar-head"><h2>@{{ detail.conversation.peer }}</h2><button @click="closeDetail">Close</button></div>
          <p v-if="detail.conversation.title">{{ detail.conversation.title }}</p>
          <p>{{ display(detail.conversation.status) }}</p>
          <p v-if="detail.conversation.reason">{{ detail.conversation.reason }}</p>
          <ul class="ar-messages">
            <li v-for="message in detail.messages" :key="message.id">
              <strong>{{ message.direction === 'in' ? 'Incoming' : display(message.state) }}</strong>
              <small>{{ time(message.created) }}</small>
              <div class="ar-text">{{ message.text }}</div><div v-if="message.error">{{ message.error }}</div>
              <div v-if="message.state === 'uncertain'" class="ar-bar">
                <button :disabled="busy" @click="reconcile(message, true)">Confirm delivery…</button>
                <button :disabled="busy" @click="reconcile(message, false)">The answer is missing…</button>
              </div>
            </li>
          </ul>
          <div class="ar-bar">
            <button :disabled="busy" @click="updateConversation('human')">Take dialogue</button>
            <button :disabled="busy" @click="updateConversation('auto')">Bring back automation</button>
            <button :disabled="busy" @click="updateConversation('done')">Conclude the dialogue</button>
            <button :disabled="busy" @click="updateConversation('ignored')">Let go</button>
          </div>
          <label>Note <textarea v-model="note" rows="2"></textarea></label>
          <button :disabled="busy || note === detail.conversation.note" @click="updateConversation(null, note)">Keep a note</button>
          <div v-if="detail.conversation.channel === 'dm'">
            <label>Manual response <textarea v-model="reply" rows="3" maxlength="1000"></textarea></label>
            <div class="ar-bar">
              <button :disabled="busy || !reply.trim()" @click="perform(async () => { await invoke('ar_send_manual', { id: selected, text: reply }); reply = ''; await refresh() })">Put the answer in line</button>
              <button :disabled="busy" @click="perform(async () => { reply = await invoke('ar_draft_reply', { id: selected }) })">Model draft</button>
            </div>
          </div>
          <button v-else :disabled="busy" @click="perform(async () => { const id = await invoke('ar_open_dm', { id: selected }); await readDetail(id) })">Open a personal dialogue</button>
        </article>
      </div>
    </template>

    <template v-else>
      <label>Profile <select v-model="runProfile" @change="refresh"><option :value="null">All</option><option v-for="profile in profiles" :key="profile.id" :value="profile.id">{{ profile.name }}</option></select></label>
      <p v-if="!runs.length">No rounds completed yet.</p>
      <div v-else class="ar-table">
        <table>
          <thead><tr><th>Start time</th><th>Profile</th><th>Account</th><th>Device</th><th>Personal</th><th>Comments</th><th>Outcome</th></tr></thead>
          <tbody><tr v-for="run in runs" :key="run.id">
            <td>{{ time(run.started_at) }}</td><td>{{ run.profile_name || '—' }}</td>
            <td>{{ platformName(run.platform) }} {{ run.account_username && '@' + run.account_username }}</td>
            <td>{{ run.serial }}</td><td>{{ run.dm.join(' / ') }}</td><td>{{ run.comments.join(' / ') }}</td>
            <td>{{ display(run.result) }} <p v-if="run.note">{{ run.note }}</p>
              <button v-if="run.paused && run.profile_id" :disabled="busy" @click="perform(() => invoke('ar_resume', { id: run.profile_id, platform: run.platform, serial: run.serial }).then(refresh))">Resume on the device</button>
            </td>
          </tr></tbody>
        </table>
      </div>
      <p v-if="runs.length">Each channel shows new dialogs, responses and transmissions to the operator.</p>
    </template>

    <dialog v-if="form" open class="ar-modal" aria-label="Profile settings" @keydown.esc.stop.prevent="requestCloseEdit()">
      <form @submit.prevent="save">
        <div class="ar-head"><h2>{{ form.id ? 'Profile settings' : 'New profile' }}</h2><button type="button" :disabled="busy" @click="requestCloseEdit">Close</button></div>
        <p v-if="error" role="alert" class="ar-error">{{ error }}</p>
        <fieldset :disabled="busy" class="ar-fields">
          <label>Title: <input v-model="form.name" required></label>
          <label><input v-model="form.enabled" type="checkbox"> Active</label>
          <div class="ar-bar"><label v-for="[key, name] in platforms" :key="key"><input v-model="form.platforms" type="checkbox" :value="key">{{ name }}</label></div>
          <label>Who to appoint? <select v-model="form.scope.mode"><option value="groups">Groups</option><option value="devices">Devices</option></select></label>
          <div v-if="form.scope.mode === 'groups'" class="ar-bar">
            <label v-for="group in groups" :key="group.id"><input v-model="form.scope.group_ids" type="checkbox" :value="group.id">{{ group.name }}</label>
            <span v-if="!groups.length">There are no device groups.</span>
          </div>
          <div v-else class="ar-bar">
            <label v-for="[id, label] in devices" :key="id"><input v-model="form.scope.serials" type="checkbox" :value="id">{{ label }}</label>
            <span v-if="!devices.length">No devices available.</span>
          </div>
          <label><input v-model="form.scope.all_accounts" type="checkbox"> All linked accounts</label>
          <p v-if="conflicts.length" role="status" class="ar-error">The same area is already occupied: {{ conflicts.join(', ') }}.</p>

          <details open><summary>Channels</summary>
            <div class="ar-fields">
              <label><input v-model="form.config.dm.enabled" type="checkbox"> Personal communications</label>
              <template v-if="form.config.dm.enabled">
                <label><input v-model="form.config.dm.accept_requests" type="checkbox"> Handle requests</label>
                <label><input v-model="form.config.dm.check_filtered_requests" type="checkbox"> Check for hidden requests</label>
                <label>Dialogues per round <input v-model.number="form.config.dm.max_threads_per_round" type="number" min="1" max="50"></label>
                <label>Contextual messages <input v-model.number="form.config.dm.context_messages" type="number" min="1" max="30"></label>
              </template>
              <label><input v-model="form.config.comment.enabled" type="checkbox"> Comments from the notices</label>
              <template v-if="form.config.comment.enabled">
                <label><input v-model="form.config.comment.baseline_first_run" type="checkbox"> The first round only remembers the comments</label>
                <label><input v-model="form.config.comment.like_when_replying" type="checkbox"> Like after the answer</label>
                <label><input v-model="form.config.comment.skip_emoji_or_link" type="checkbox"> Skip emojis and references</label>
                <label>Responses to the round <input v-model.number="form.config.comment.max_replies_per_round" type="number" min="1" max="50"></label>
              </template>
            </div>
          </details>

          <details open><summary>Rules</summary>
            <label>Block-list <textarea :value="form.config.blocklist.join('\n')" rows="2" placeholder="One sentence per line" @change="form.config.blocklist = lines($event.target.value)"></textarea></label>
            <div v-for="(rule, i) in form.config.rules" :key="rule" class="ar-card ar-fields">
              <div class="ar-bar">
                <label>Rule {{ i + 1 }} <input v-model="rule.name" required></label>
                <label><input v-model="rule.enabled" type="checkbox"> Included</label>
                <button type="button" :disabled="i === 0" @click="moveRule(i, -1)">Higher</button>
                <button type="button" :disabled="i + 1 === form.config.rules.length" @click="moveRule(i, 1)">Below</button>
                <button type="button" @click="form.config.rules.splice(i, 1)">Put it away</button>
              </div>
              <div class="ar-bar">
                <label><input v-model="rule.dm" type="checkbox"> Personal</label>
                <label><input v-model="rule.comment" type="checkbox"> Comments</label>
                <label>Coincidence <select v-model="rule.match_mode"><option value="contains">Contains</option><option value="exact">Exactly</option></select></label>
                <label>Action <select v-model="rule.action"><option v-for="[key, title] in actions" :key="key" :value="key">{{ title }}</option></select></label>
              </div>
              <label>Phrases <textarea :value="rule.triggers.join('\n')" rows="2" @change="rule.triggers = lines($event.target.value)"></textarea></label>
              <template v-if="rule.action === 'reply'">
                <label v-if="rule.comment"><input v-model="rule.comment_dm_followup" type="checkbox"> After the comment, write to personal</label>
                <label v-if="rule.dm || rule.comment_dm_followup">Options for personal response <textarea :value="rule.dm_replies.join('\n')" @change="rule.dm_replies = lines($event.target.value)"></textarea></label>
                <label v-if="rule.comment">Options for reply to comment <textarea :value="rule.comment_replies.join('\n')" @change="rule.comment_replies = lines($event.target.value)"></textarea></label>
              </template>
              <label v-if="rule.action === 'handoff'"><input v-model="rule.soothe_on_handoff" type="checkbox"> Notify the operator of the transfer</label>
            </div>
            <button type="button" @click="form.config.rules.push(ruleDefaults())">Add a rule</button>
          </details>

          <details><summary>Model, backup response and transmission to operator</summary>
            <div class="ar-fields">
              <label><input v-model="form.config.ai.enabled" type="checkbox"> The model can respond without a matching rule</label>
              <label>Information for the model <textarea v-model="form.config.ai.knowledge" rows="4"></textarea></label>
              <div class="ar-bar">
                <label>Style <input v-model="form.config.ai.style"></label>
                <label>Language <input :value="form.config.ai.language || ''" @input="form.config.ai.language = $event.target.value || null"></label>
                <label>Personal symbols <input v-model.number="form.config.ai.max_dm_chars" type="number" min="20" max="1000"></label>
                <label>Commentary symbols <input v-model.number="form.config.ai.max_comment_chars" type="number" min="20" max="500"></label>
                <label>When the model fails <select v-model="form.config.ai.on_error"><option value="handoff">Transmit it to the operator</option><option value="fallback">Standby response</option></select></label>
              </div>
              <label><input v-model="form.config.fallback.enabled" type="checkbox"> Standby response</label>
              <label v-if="form.config.fallback.enabled">Personal <textarea v-model="form.config.fallback.dm"></textarea></label>
              <label v-if="form.config.fallback.enabled">Comments <textarea v-model="form.config.fallback.comment"></textarea></label>
              <label><input v-model="form.config.handoff.on_ai_unsure" type="checkbox"> Transmit to the operator when the model is uncertain</label>
              <label><input v-model="form.config.handoff.on_media" type="checkbox"> Transmitting media messages</label>
              <label><input v-model="form.config.handoff.notify" type="checkbox"> Notify the operator</label>
              <label><input v-model="form.config.handoff.soothe_enabled" type="checkbox"> Send a transmission message</label>
              <label v-if="form.config.handoff.soothe_enabled">Notification of transfer <textarea v-model="form.config.handoff.soothe_text"></textarea></label>
              <label>Auto-response to dialogue <input v-model.number="form.config.handoff.max_auto_rounds" type="number" min="0" max="20"></label>
            </div>
          </details>

          <details><summary>Schedule and limits</summary>
            <div class="ar-fields">
              <div class="ar-bar">
                <label>Interval, mine <select v-model="form.config.pacing.interval_minutes"><option v-for="n in [10, 15, 20, 30, 60]" :key="n" :value="n">{{ n }}</option></select></label>
                <label><input type="checkbox" :checked="!!form.config.pacing.work_hours" @change="form.config.pacing.work_hours = $event.target.checked ? { start: '09:00', end: '23:00' } : null"> Only during working hours</label>
                <template v-if="form.config.pacing.work_hours">
                  <label>S <input v-model="form.config.pacing.work_hours.start" type="time"></label>
                  <label>Do <input v-model="form.config.pacing.work_hours.end" type="time"></label>
                </template>
              </div>
              <div class="ar-bar"><label v-for="(day, i) in days" :key="day"><input v-model="form.config.pacing.weekdays" type="checkbox" :value="i + 1">{{ day }}</label></div>
              <label>If the device is occupied <select v-model="form.config.pacing.busy_policy"><option value="priority">Next in line</option><option value="queue">Back of the queue</option><option value="skip">Skip the round</option></select></label>
              <div class="ar-bar">
                <label>Minimum waiting for a response, c <input v-model.number="form.config.pacing.reply_delay.min_secs" type="number" min="0"></label>
                <label>Maximum expectation, with <input v-model.number="form.config.pacing.reply_delay.max_secs" type="number" min="0"></label>
              </div>
              <div class="ar-bar">
                <label>Daily replies <input v-model.number="form.config.limits.daily_replies_per_account" type="number" min="1" max="1000"></label>
                <label>Repeat phrases per day <input v-model.number="form.config.limits.phrase_uses_per_24h" type="number" min="1" max="1000"></label>
                <label>Pause after consecutive failures <input v-model.number="form.config.limits.pause_after_failed_rounds" type="number" min="1" max="20"></label>
              </div>
            </div>
          </details>

          <details><summary>Check the incoming message</summary>
            <div class="ar-fields">
              <label>Canal <select v-model="test.channel"><option value="dm">Personal communications</option><option value="comment">Commentary</option></select></label>
              <label>From whom? <input v-model="test.peer_username" placeholder="@name"></label>
              <label><input v-model="test.has_media" type="checkbox"> There's media</label>
              <label>Introductory text <textarea v-model="test.text"></textarea></label>
              <div class="ar-bar"><button type="button" @click="testRule(false)">Check the rules</button><button type="button" @click="testRule(true)">Check with the model</button></div>
              <div v-if="answer" role="status">
                <p v-if="answer.needs_ai">The solution needs a model.</p>
                <p v-if="answer.decision?.detail?.line">{{ answer.decision.detail.line.text }}</p>
                <p v-if="answer.decision?.detail?.reason || answer.decision?.detail?.kind">{{ answer.decision.detail.reason?.kind || answer.decision.detail.kind }}</p>
                <p v-if="answer.explanation?.rule">Rule “{{ answer.explanation.rule }}» · {{ answer.explanation.trigger }}</p>
                <p v-if="answer.explanation?.blocklisted">Block list · {{ answer.explanation.blocklisted }}</p>
              </div>
            </div>
          </details>
        </fieldset>
        <div class="ar-bar ar-footer"><button type="submit" :disabled="busy">Save profile</button></div>
      </form>
    </dialog>

    <dialog v-if="confirmation" open class="ar-confirm" :aria-label="confirmation.title" @keydown.esc.stop.prevent="confirmation = null">
      <h2>{{ confirmation.title }}</h2><p>{{ confirmation.text }}</p>
      <label v-if="confirmation.deleteProfile"><input v-model="clearWithProfile" type="checkbox"> Remove dialogues with confirmed outcomes</label>
      <div class="ar-bar"><button @click="confirmation = null">Cancel</button><button @click="confirmAction">{{ confirmation.label }}</button></div>
    </dialog>
  </section>
</template>

<style scoped>
.auto-reply { display: grid; gap: 1rem; padding: 1rem 0; }
.ar-head, .ar-bar, .ar-profile { display: flex; align-items: center; gap: .65rem; flex-wrap: wrap; }
.ar-head, .ar-profile { justify-content: space-between; }
.ar-head h1, .ar-head h2, .ar-profile h2, .ar-profile p { margin: 0; }
.ar-head p { margin: .35rem 0 0; }
.ar-card, details { border: 1px solid var(--border, #454c57); padding: .85rem; border-radius: .65rem; }
.ar-bar button[aria-pressed="true"], .ar-conversation[aria-pressed="true"] { outline: 2px solid var(--accent, #738aff); }
.ar-columns { display: grid; gap: .8rem; }
.ar-split { grid-template-columns: minmax(13rem, 1fr) minmax(18rem, 2fr); }
.ar-conversation { display: grid; width: 100%; text-align: left; gap: .25rem; margin-bottom: .4rem; }
.ar-error { color: var(--danger, #dc5656); overflow-wrap: anywhere; }
.ar-messages { list-style: none; padding: 0; max-height: 28rem; overflow-y: auto; }
.ar-messages li { padding: .65rem 0; border-bottom: 1px solid var(--border, #454c57); overflow-wrap: anywhere; }
.ar-messages small { margin-left: .65rem; }
.ar-text { white-space: pre-wrap; }
.ar-table { overflow-x: auto; }
.ar-table td, .ar-table th { text-align: left; padding: .45rem; }
.ar-modal, .ar-confirm { position: fixed; z-index: 30; max-height: 86vh; overflow: auto; width: min(54rem, 91vw); top: 6vh; inset-inline: 0; box-shadow: 0 0 0 100vmax #0008; }
.ar-confirm { width: min(30rem, 91vw); top: 24vh; z-index: 31; }
.ar-fields { display: grid; gap: .75rem; margin: .8rem 0 0; border: 0; padding: 0; min-width: 0; }
.ar-modal details > :not(summary) { margin-top: .7rem; }
.ar-modal summary { cursor: pointer; font-weight: 650; }
.auto-reply textarea { display: block; width: 100%; box-sizing: border-box; }
.ar-footer { justify-content: flex-end; margin-top: 1rem; }
@media (max-width: 740px) { .ar-split { grid-template-columns: 1fr; } }
</style>
