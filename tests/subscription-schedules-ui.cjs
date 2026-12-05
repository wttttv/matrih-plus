const assert = require('node:assert/strict')
const { chromium } = require('playwright-core')

async function check() {
  const { createServer, preview } = await import('vite')
  const packed = process.env.MATRIH_TEST_PACKED_DIST
  const server = packed
    ? await preview({ build: { outDir: packed }, preview: { port: 0 }, logLevel: 'error' })
    : await createServer({ server: { port: 0 }, logLevel: 'error' })
  if (!packed) await server.listen()
  let browser
  try {
    browser = await chromium.launch({ headless: true, executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE })
    const page = await browser.newPage()
    page.setDefaultTimeout(7500)
    await page.addInitScript(() => {
      let saved
      let review = true
      window.requests = []
      window.__TAURI_INTERNALS__ = { transformCallback: () => 1, invoke: async (name, args = {}) => {
        window.requests.push({ name, args })
        const target = { username: 'owner', serial: 'A', package: 'com.instagram.barcelona', android_user: 12 }
        switch (name) {
          case 'devices': return [{ serial: 'A', real_serial: 'A', model: 'Fixture', state: 'device' }]
          case 'settings': case 'load_launch_options': return {}
          case 'list_warmup_plans': case 'material_groups': return []
          case 'task_counts': return [0, 0, 1, 0]
          case 'list_schedule_templates_paged': return { data: saved ? [{ origin: 'template', plan: saved }] : [], total: saved ? 1 : 0 }
          case 'save_schedule_template': saved = { ...args.template, id: 1 }; return 1
          case 'get_schedule_template': return { origin: 'template', plan: saved }
          case 'list_tasks_paged': return { total: 1, data: [{ id: 91, ...target, platform: 'threads', script: 'unfollow_all',
            status: 2, retry_count: 0, start: 0, message: 'Fixture', source: 'schedule',
            config: { scheduled_unfollow_scan: {}, ...(review ? { scheduled_unfollow_review: 'waiting' } : {}) } }] }
          case 'read_scheduled_unfollow': return { token: 'proof', target, names: ['alice', 'bob'] }
          case 'approve_scheduled_unfollow': review = false; return args.accept ? [92, 93] : []
          default: return null
        }
      }}
    })
    await page.goto(server.resolvedUrls.local[0])
    await page.getByRole('navigation', { name: 'Main navigation' }).getByRole('button', { name: 'Schedule templates' }).click()
    await page.getByRole('button', { name: 'Create a template' }).click()
    const schedule = page.locator('.template-page')
    await schedule.getByLabel('Title:', { exact: true }).fill('Working week')
    await page.getByRole('button', { name: 'Choose all' }).click()
    const slots = schedule.getByLabel('Script', { exact: true })
    for (const [platform, expectedPackage] of [['instagram', 'com.instagram.android'], ['threads', 'com.instagram.barcelona']]) {
      await page.getByRole('button', { name: 'Add a slot' }).click()
      await slots.last().selectOption('follow_back')
      await page.getByRole('button', { name: 'Set up parameters' }).last().click()
      await schedule.getByLabel('Platform').selectOption(platform)
      await schedule.getByLabel('Send a message after you subscribe').check()
      assert.equal(await page.getByRole('button', { name: 'Save the parameters' }).isDisabled(), true)
      await schedule.getByLabel('Text of the communication').fill(`fixture\n${platform}`)
      await schedule.getByLabel('Add an emoji').check()
      assert.equal(await schedule.getByLabel('Comma packages').inputValue(), expectedPackage)
      await page.getByRole('button', { name: 'Save the parameters' }).click()

      await page.getByRole('button', { name: 'Add a slot' }).click()
      await slots.last().selectOption('unfollow_all')
      await page.getByRole('button', { name: 'Set up parameters' }).last().click()
      await schedule.getByLabel('Platform').selectOption(platform)
      assert.equal(await schedule.getByLabel('Text of the communication').count(), 0)
      await page.getByRole('button', { name: 'Save the parameters' }).click()
    }
    await page.getByRole('button', { name: 'Save the template' }).click()
    await page.getByText('Working week').waitFor()
    const saved = await page.evaluate(() => requests.find(request => request.name === 'save_schedule_template').args.template)
    assert.deepEqual(saved.slots.map(({ script_name, script_args }) => [script_name, script_args.platform]), [
      ['follow_back', 'instagram'], ['unfollow_all', 'instagram'], ['follow_back', 'threads'], ['unfollow_all', 'threads'],
    ])
    assert.equal(saved.slots[2].script_args.message_content, 'fixture\nthreads')
    assert.equal(saved.slots[2].script_args.insert_emoji, true)
    assert.equal('max_follow_count' in saved.slots[2].script_args, false)
    await page.getByRole('button', { name: 'View the slots' }).click()
    await page.getByRole('dialog').getByText(/Ответная подписка/).first().waitFor()
    await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click()

    await page.getByRole('navigation', { name: 'Main navigation' }).getByRole('button', { name: 'Tasks' }).click()
    await page.getByRole('button', { name: 'Review list' }).click()
    const dialog = page.getByRole('dialog', { name: 'Confirm the unfollow list' })
    await dialog.getByText('@alice', { exact: true }).waitFor()
    await dialog.getByText('@bob', { exact: true }).waitFor()
    await dialog.getByText(/Android 12/).waitFor()
    await dialog.getByRole('button', { name: 'Confirm unfollow' }).click()
    await dialog.waitFor({ state: 'hidden' })
    const decisions = await page.evaluate(() => requests.filter(request => request.name === 'approve_scheduled_unfollow'))
    assert.deepEqual(decisions.map(request => request.args), [{ task: 91, token: 'proof', accept: true }])
    console.log('Schedule UI: both slots and platforms, snapshot, viewing, and one approval of the proved list passed')
  } finally {
    await browser?.close()
    if (server.close) await server.close()
    else await new Promise(resolve => server.httpServer.close(resolve))
  }
}

check().catch(error => { console.error(error); process.exitCode = 1 })
