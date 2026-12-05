const { chromium } = require('playwright-core')
const assert = require('node:assert/strict')
async function run() {
  const { createServer } = await import('vite')
  const server = await createServer({
    server: { port: 0, strictPort: false },
    logLevel: 'error',
  })
  await server.listen()
  let browser
  try {
    browser = await chromium.launch({
      executablePath:
        process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || chromium.executablePath(),
      headless: true,
    })
    const p = await browser.newPage()
    await p.addInitScript(() => {
      window.phones = ['one', 'two'].map((serial) => ({
        serial,
        real_serial: serial,
        model: serial,
        state: 'device',
        usb: true,
      }))
      window.streams = []
      window.events = []
      window.sockets = []
      const callbacks = []
      window.__TAURI_INTERNALS__ = {
        transformCallback: (fn) => {
          return callbacks.push(fn) - 1
        },
        invoke: async (cmd, args) => {
          if (cmd === 'plugin:event|listen' && args.event === 'devices-changed') window.deviceEvent = callbacks[args.handler]
          if (cmd === 'devices') {
            if (window.snapshotCalls) window.snapshotCalls.push(args.snapshot)
            if (args.snapshot === 'A') await new Promise(resolve => { window.finishSnapshot = resolve })
            return structuredClone(phones)
          }
          if (cmd === 'mirror') {
            streams.push({ ...args, closed: false })
            return 'ws://test/' + (streams.length - 1)
          }
        },
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} }
      window.VideoDecoder = class {
        constructor({ output }) {
          this.output = output
          this.state = 'unconfigured'
        }
        configure({ codec }) {
          if (codec !== 'avc1.42001e') throw Error('Unexpected video codec: ' + codec)
          this.state = 'configured'
        }
        decode(chunk) {
          if (this.state !== 'configured' || chunk.type !== 'key') {
            throw Error('First frame must be a keyframe after configuration')
          }
          const canvas = document.createElement('canvas')
          canvas.width = 200
          canvas.height = 400
          this.output(new VideoFrame(canvas, { timestamp: chunk.timestamp }))
        }
        close() {
          this.state = 'closed'
        }
      }
      function packet(flags, bytes) {
        const buffer = new ArrayBuffer(12 + bytes.length)
        const view = new DataView(buffer)
        view.setBigUint64(0, flags)
        view.setUint32(8, bytes.length)
        new Uint8Array(buffer, 12).set(bytes)
        return { data: buffer }
      }
      window.WebSocket = class {
        static OPEN = 1
        constructor(url) {
          this.index = Number(url.split('/').pop())
          window.sockets[this.index] = this
          this.readyState = 1
          queueMicrotask(() => {
            this.onmessage?.({ data: JSON.stringify({ codec: 'h264' }) })
            this.onmessage?.(packet(1n << 63n, [0, 0, 0, 1, 0x67, 0x42, 0, 0x1e]))
            this.onmessage?.(packet(1n << 62n, [0, 0, 0, 1, 0x65]))
          })
        }
        send(msg) {
          events.push({ ...JSON.parse(msg), index: this.index })
        }
        close() {
          this.readyState = 3
          streams[this.index].closed = true
        }
      }
    })
    await p.goto(server.resolvedUrls.local[0])
    await p.getByRole('button', { name: 'Open screen' }).first().click()
    const canvas = p.locator('canvas[aria-label="Phone screen"]')
    await canvas.waitFor({ state: 'visible' })
    await p.evaluate(() => {
      const c = document.querySelector('canvas[aria-label="Phone screen"]'),
        r = c.getBoundingClientRect()
      let now = 2000
      const old = performance.now.bind(performance)
      performance.now = () => now
      const ev = (type, y, t) => {
        now = t
        c.dispatchEvent(
          new PointerEvent(type, {
            button: 0,
            pointerId: 7,
            clientX: r.left + 0.25 * r.width,
            clientY: r.top + (y / 400) * r.height,
            bubbles: true,
          }),
        )
      }
      ev('pointerdown', 300, 2000)
      ev('pointermove', 250, 2001)
      ev('pointermove', 220, 2007)
      ev('pointermove', 180, 2019)
      ev('pointerleave', 179, 2020)
      performance.now = old
      for (const [code, key] of [
        ['F1', 'F1'],
        ['CapsLock', 'CapsLock'],
        ['ShiftLeft', 'Shift'],
        ['ShiftRight', 'Shift'],
        ['ControlLeft', 'Control'],
        ['AltRight', 'Alt'],
      ])
        for (const type of ['keydown', 'keyup'])
          c.dispatchEvent(
            new KeyboardEvent(type, {
              code,
              key,
              ctrlKey: code === 'ControlLeft',
              altKey: code === 'AltRight',
              bubbles: true,
            }),
          )
    })
    const data = await p.evaluate(() => ({ streams, events }))
    assert.deepEqual(
      data.events
        .filter((x) => x.type === 'touch')
        .map((x) => [x.operation, Math.round(x.y * 400)]),
      [
        ['d', 300],
        ['m', 250],
        ['m', 180],
        ['u', 179],
      ],
    )
    assert.deepEqual(
      data.events.filter((x) => x.type === 'key').map((x) => x.code),
      [131, 131, 115, 115, 59, 59, 60, 60, 113, 113, 58, 58],
    )
    assert.equal(data.streams.filter((x) => x.serial === 'two').length, 1)
    assert.equal(data.streams.find((x) => x.serial === 'two').closed, false)
    await canvas.evaluate((c) => {
      const r = c.getBoundingClientRect()
      for (const [type, x] of [
        ['pointerdown', 100],
        ['pointerleave', 201],
      ]) {
        c.dispatchEvent(
          new PointerEvent(type, {
            button: 0,
            pointerId: 2,
            clientX: r.left + (x * r.width) / 200,
            clientY: r.top + r.height / 2,
            bubbles: true,
          }),
        )
      }
    })
    assert.equal(
      await p.evaluate(() => events.filter((x) => x.type === 'touch').at(-1).x),
      1.005,
    )
    await p.getByRole('button', { name: 'Display settings' }).click()
    await p.locator('select:visible').nth(1).selectOption('720')
    await p.getByRole('button', { name: 'Save' }).click()
    assert.equal(
      await p.evaluate(() => localStorage.getItem('screenResolutionSmall')),
      null,
    )
    await p.waitForFunction(() => streams.some((s) => s.large && s.size === 720 && !s.closed))
    const largeChange = await p.evaluate(() => streams)
    assert.equal(largeChange.filter((s) => !s.large).length, data.streams.filter((s) => !s.large).length)
    const currentLarge = largeChange.findIndex((s) => s.large && !s.closed)
    await p.getByRole('button', { name: 'Display settings' }).click()
    await p.locator('select:visible').nth(0).selectOption('480')
    await p.getByRole('button', { name: 'Save' }).click()
    await p.waitForFunction(() => streams.some((s) => !s.large && s.size === 480))
    const previewChange = await p.evaluate(() => streams)
    assert.equal(previewChange[currentLarge].closed, false)
    assert.equal(
      previewChange.filter((s) => s.large).length,
      largeChange.filter((s) => s.large).length,
    )
    const originalPreview = data.streams.findIndex((s) => s.serial === 'two')
    assert.equal(previewChange[originalPreview].closed, true)
    await p.getByRole('button', { name: 'Display settings' }).click()
    const selects = p.locator('select:visible')
    await selects.nth(0).selectOption('720')
    await selects.nth(1).selectOption('480')
    await selects.nth(2).selectOption('10')
    await selects.nth(3).selectOption('24')
    await p.getByRole('button', { name: 'Save' }).click()
    await canvas.waitFor({ state: 'visible' })
    await p.waitForFunction(() =>
      streams.some((x) => x.large && x.size === 480 && x.fps === 24),
    )
    const changed = await p.evaluate(() => ({ events, streams }))
    assert.ok(
      changed.streams.some((s) => !s.large && s.serial === 'two' && s.size === 720 && s.fps === 10),
    )
    assert.ok(changed.events.every((e) => changed.streams[e.index].large))
    await p.evaluate(async () => {
      phones.push({ ...phones[0], serial: '192.0.2.1:5555', usb: false })
      await deviceEvent({})
    })
    assert.equal(await p.locator('.toolbar .serial').textContent(), 'one')
    await p.evaluate(async () => {
      phones[0].state = 'offline'
      await deviceEvent({})
    })
    assert.equal(await p.locator('.toolbar .serial').textContent(), 'one')
    await p.waitForFunction(
      () =>
        document.querySelector('.toolbar .serial')?.textContent ===
        '192.0.2.1:5555',
      null,
      { timeout: 11000 },
    )
    assert.equal(await p.locator('.grid article').count(), 2)
    await p.evaluate(() => {
      const i = streams.findLastIndex((s) => s.large && !s.closed)
      if (streams[i].serial !== 'one')
        throw Error('Change of address interrupts live flow')
      sockets[i].onclose()
    })
    await p.waitForFunction(
      () => streams.some((s) => s.large && s.serial === '192.0.2.1:5555'),
      {},
      { timeout: 11000 },
    )
    await p.evaluate(async () => {
      phones[0].state = 'device'
      const tcp = phones.find(phone => !phone.usb)
      tcp.state = 'offline'
      tcp.real_serial = 'pending_auth_' + tcp.serial
      await deviceEvent({})
    })
    await p.waitForFunction(() => document.querySelector('.toolbar .serial')?.textContent === 'one')
    assert.equal(await p.locator('.grid article').count(), 2)
    await p.evaluate(async () => {
      window.savedRows = phones
      phones = []
      await deviceEvent({})
    })
    assert.equal(await canvas.count(), 1)
    await p.evaluate(async () => {
      phones = savedRows
      await deviceEvent({})
    })
    assert.equal(await canvas.count(), 1)
    await p.evaluate(async () => {
      phones = []
      await deviceEvent({})
    })
    assert.equal(await canvas.count(), 1)
    await p.waitForFunction(() => document.querySelectorAll('.grid article').length === 0, null, {timeout: 8000})
    assert.equal(await canvas.count(), 0)
    await p.reload()
    await p.waitForFunction(() =>
      streams.some((s) => !s.large && s.size === 720 && s.fps === 10),
    )
    const snapshots = await p.evaluate(async () => {
      window.snapshotCalls = []
      const active = deviceEvent({ payload: 'A' })
      for (const payload of ['B', 'C', '']) deviceEvent({ payload })
      deviceEvent({})
      window.finishSnapshot()
      await active
      return snapshotCalls
    })
    assert.deepEqual(snapshots, ['A', ''])
    console.log(
      'PASS: gesture, both modifiers, function keys, two-device grid, stream reconfiguration, persistence and transport change',
    )
  } finally {
    await browser?.close()
    await server.close()
  }
}
run().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
