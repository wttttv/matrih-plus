<script setup>
import { ref, onMounted, onBeforeUnmount, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { videoPlayer } from './video.js'

const emit = defineEmits(['error'])
const props = defineProps({
  serial: String,
  large: Boolean,
  size: Number,
  fps: Number,
})
const canvas = ref(null),
  ready = ref(false),
  status = ref('Connection…')
let ws,
  player,
  retry,
  firstFrame,
  disposed = false,
  attempts = 0,
  generation = 0
let pointer = null,
  lastMove = -Infinity,
  lastPoint,
  pressed = new Map()
const keys = {
  Enter: 66,
  Backspace: 67,
  Delete: 112,
  Tab: 61,
  Escape: 111,
  ArrowUp: 19,
  ArrowDown: 20,
  ArrowLeft: 21,
  ArrowRight: 22,
  Home: 3,
  End: 123,
  PageUp: 92,
  PageDown: 93,
  Space: 62,
  ShiftLeft: 59,
  ShiftRight: 60,
  ControlLeft: 113,
  ControlRight: 114,
  AltLeft: 57,
  AltRight: 58,
  CapsLock: 115,
  ...Object.fromEntries(
    Array.from({ length: 12 }, (_, i) => ['F' + (i + 1), 131 + i]),
  ),
}

function send(event) {
  if (props.large && ready.value && ws?.readyState === WebSocket.OPEN)
    ws.send(JSON.stringify(event))
}
function point(event) {
  const c = canvas.value,
    rect = c.getBoundingClientRect()
  const fraction = (n) => Number(n.toFixed(4))
  return {
    x: fraction((event.clientX - rect.left) / rect.width),
    y: fraction((event.clientY - rect.top) / rect.height),
    width: c.width,
    height: c.height,
  }
}
function touch(op, event) {
  lastPoint = point(event)
  send({ type: 'touch', operation: op, ...lastPoint })
}
function down(e) {
  if (!props.large || !ready.value || pointer !== null) return
  e.preventDefault()
  canvas.value.focus({ preventScroll: true })
  pointer = e.pointerId
  touch('d', e)
}
function move(e) {
  if (pointer !== e.pointerId || performance.now() - lastMove < 16) return
  lastMove = performance.now()
  touch('m', e)
}
function up(e) {
  if (pointer !== e.pointerId) return
  pointer = null
  touch('u', e)
}
function release() {
  if (pointer !== null) {
    pointer = null
    send({ type: 'touch', operation: 'u', ...lastPoint })
  }
  for (const code of pressed.values()) send({ type: 'key', down: false, code })
  pressed.clear()
}
function key(e, isDown) {
  if (!props.large || !ready.value) return
  if (e.code === 'MetaLeft' || e.code === 'MetaRight') {
    e.preventDefault()
    return
  }
  if ((e.metaKey || e.ctrlKey) && ['c', 'v'].includes(e.key.toLowerCase()))
    return
  e.preventDefault()
  const code = keys[e.code] ?? keys[e.key]
  if (code !== undefined) {
    send({ type: 'key', down: isDown, code })
    if (isDown) pressed.set(e.code, code)
    else pressed.delete(e.code)
  } else if (
    isDown &&
    !e.ctrlKey &&
    !e.altKey &&
    !e.metaKey &&
    (e.key.length === 1 ||
      [
        'Comma',
        'Period',
        'Semicolon',
        'Quote',
        'BracketLeft',
        'BracketRight',
        'Backquote',
        'Slash',
        'Backslash',
        'Minus',
        'Equal',
      ].includes(e.code))
  ) {
    send({ type: 'text', text: e.key })
  }
}
async function replaceText(text) {
  if (!text) return
  const handled = await invoke('replace_text', { serial: props.serial, text })
  if (handled) return
  if (!ready.value || ws?.readyState !== WebSocket.OPEN)
    throw new Error('The phone screen isn\'t ready yet')
  // Without FastInputIME, select the field contents and paste via Android.
  send({ type: 'paste', text })
}
defineExpose({ replaceText, focus: () => canvas.value?.focus() })
function copy(e) {
  if (
    e.defaultPrevented ||
    !props.large ||
    !ready.value ||
    !document.hasFocus() ||
    document.activeElement !== canvas.value ||
    window.getSelection()?.toString() ||
    document.querySelector('dialog[open]')
  )
    return
  e.preventDefault()
  send({ type: 'copy' })
}
function paste(e) {
  if (
    !props.large ||
    !ready.value ||
    !document.hasFocus() ||
    document.querySelector('dialog[open]') ||
    e.target.closest?.('input,textarea,select,[contenteditable="true"]')
  )
    return
  const text = e.clipboardData?.getData('text/plain')
  if (text) {
    e.preventDefault()
    replaceText(text).catch((error) => emit('error', String(error)))
  }
}
function disconnect() {
  clearTimeout(firstFrame)
  if (ws) {
    ws.onopen = ws.onclose = ws.onmessage = ws.onerror = null
    ws.close()
    ws = null
  }
  player?.close()
  player = null
  ready.value = false
  pointer = null
  pressed.clear()
}
async function connect() {
  clearTimeout(retry)
  disconnect()
  const id = ++generation
  status.value = 'Connection…'
  function fail(error) {
    if (disposed || generation !== id) return
    generation++
    disconnect()
    status.value = String(error?.message || error || 'Communication interrupted')
    retry = setTimeout(connect, Math.min(30000, 2000 * 2 ** attempts++))
  }
  try {
    const url = await invoke('mirror', {
      serial: props.serial,
      large: props.large,
      size: props.size,
      fps: props.fps,
    })
    if (disposed || generation !== id) return
    const frameReady = () => {
      if (!ready.value) {
        ready.value = true
        clearTimeout(firstFrame)
        if (props.large) canvas.value.focus()
      }
      attempts = 0
    }
    ws = new WebSocket(url)
    ws.binaryType = 'arraybuffer'
    ws.onmessage = (e) => {
      try {
        if (typeof e.data === 'string') {
          const meta = JSON.parse(e.data)
          if (typeof meta.clipboard === 'string') {
            if (
              document.hasFocus() &&
              document.activeElement === canvas.value &&
              !window.getSelection()?.toString()
            )
              invoke('write_clipboard', { text: meta.clipboard }).catch((e) =>
                emit('error', String(e)),
              )
            return
          }
          if (meta.error) return fail(meta.error)
          if (meta.codec !== 'h264') return fail('Unknown screen codec')
          player = videoPlayer(canvas.value, frameReady, fail)
        } else player.packet(e.data)
      } catch (err) {
        fail(err)
      }
    }
    ws.onclose = () => fail('Phone connection closed')
    ws.onerror = () => fail('I was unable to connect to the broadcast')
    firstFrame = setTimeout(() => fail('The phone didn\'t transmit the first frame'), 16000)
  } catch (err) {
    fail(err)
  }
}
watch([() => props.size, () => props.fps], connect)
onMounted(() => {
  if (props.large) window.addEventListener('paste', paste)
  connect()
})
onBeforeUnmount(() => {
  window.removeEventListener('paste', paste)
  release()
  disposed = true
  generation++
  clearTimeout(retry)
  disconnect()
})
</script>
<template>
  <div class="screen" :class="{ large }">
    <canvas
      ref="canvas"
      width="9"
      height="16"
      :tabindex="large ? 0 : -1"
      :aria-label="large ? 'Phone screen' : 'Phone preview'"
      @contextmenu.prevent
      @pointerdown="down"
      @pointermove="move"
      @pointerup="up"
      @pointerleave="up"
      @pointercancel="release"
      @lostpointercapture="release"
      @keydown="key($event, true)"
      @keyup="key($event, false)"
      @blur="release"
      @copy="copy"
      :style="{ visibility: ready ? 'visible' : 'hidden' }"
    ></canvas>
    <span v-if="!ready" class="screen-status" role="status">{{ status }}</span>
  </div>
</template>
