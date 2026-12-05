import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'

export const running = ref(false)
export const stopping = ref(false)
export const outcomes = ref({})
export const history = ref([])
export const historyError = ref('')
export const progress = ref('')
let currentRun
let revision = 0

export async function refreshHistory() {
  const request = ++revision
  try {
    const rows = await invoke('profile_history')
    if (revision === request) {
      history.value = rows ?? []
      historyError.value = ''
    }
  } catch (e) {
    if (revision === request) historyError.value = String(e)
  }
}

export async function collect(accounts, findPhone) {
  if (running.value || !accounts.length) return
  running.value = true
  stopping.value = false
  outcomes.value = {}
  try {
    for (const [index, a] of accounts.entries()) {
      if (stopping.value) {
        outcomes.value[a.id] = 'Cancelled'
        continue
      }
      const phone = findPhone(a.device)
      progress.value = (index + 1) + ' of ' + accounts.length + ' · @' + (a.username || '—')
      if (!phone || phone.state !== 'device') {
        outcomes.value[a.id] = a.device ? 'Offline phone' : 'Phone\'s not assigned'
        continue
      }
      currentRun = crypto.randomUUID()
      try {
        outcomes.value[a.id] = await invoke('profile_collect', {
          id: a.id, serial: phone.serial, run: currentRun,
        })
      } catch (e) {
        outcomes.value[a.id] = String(e)
      } finally {
        currentRun = null
      }
      await refreshHistory()
    }
  } finally {
    running.value = false
    stopping.value = false
    progress.value = ''
  }
}

export async function stop() {
  stopping.value = true
  try {
    if (currentRun) await invoke('profile_stop', { run: currentRun })
  } catch (e) { historyError.value = String(e) }
}
