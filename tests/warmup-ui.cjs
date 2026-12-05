const assert = require('node:assert/strict')
const { chromium } = require('playwright-core')

async function check() {
  const { createServer } = await import('vite')
  const server = await createServer({ server: { port: 0 }, logLevel: 'error' })
  await server.listen()
  let browser
  try {
    browser = await chromium.launch({
      headless: true,
      executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,
    })
    const page = await browser.newPage()
    await page.addInitScript(() => {
      window.warmupCalls = []
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => 1,
        invoke: async (cmd, args) => {
          if (cmd === 'devices')
            return [
              {
                serial: 'fixture',
                real_serial: 'fixture',
                model: 'Fixture',
                state: 'device',
              },
              ...(localStorage.getItem('fixture.mixed')
                ? [
                    {
                      serial: 'B',
                      real_serial: 'B',
                      model: 'Extra',
                      state: 'device',
                    },
                  ]
                : []),
            ]
          if (cmd === 'save_warmup_plan') {
            const plans = JSON.parse(
              localStorage.getItem('fixture.plans') || '[]',
            )
            const plan = { ...args.plan, id: args.plan.id ?? 1 }
            localStorage.setItem(
              'fixture.plans',
              JSON.stringify([...plans.filter((p) => p.id !== plan.id), plan]),
            )
            return
          }
          if (cmd === 'list_warmup_plans')
            return JSON.parse(localStorage.getItem('fixture.plans') || '[]')
          if (cmd === 'preview_warmup_assignment')
            return [
              {
                serial: 'fixture',
                package: args.context.platform === 'threads' ? 'com.instagram.barcelona' : 'com.instagram.android',
                username: null,
              },
            ]
          if (cmd === 'create_warmup_assignment')
            return window.warmupCalls.push([cmd, args])
          if (cmd === 'warmup_completion_test') {
            if (
              args.config.api_key !== 'offline-key' ||
              args.config.model !== 'offline-model'
            )
              throw Error('Settings not transmitted')
            return 'Local imitation response'
          }
          if (cmd === 'warmup_primary_groups')
            return JSON.parse(localStorage.getItem('fixture.primary') || '{}')
          if (cmd === 'load_warmup_profile' && args?.group > 0)
            return { like_probable: 31 }
          if (cmd === 'load_warmup_profile')
            return JSON.parse(localStorage.getItem('fixture.profile') || '{}')
          if (cmd === 'save_warmup_profile')
            return localStorage.setItem(
              'fixture.profile',
              JSON.stringify(args.changes),
            )
          if (cmd === 'task_close_app')
            return localStorage.getItem('fixture.close') !== 'false'
          if (cmd === 'set_task_close_app')
            return localStorage.setItem('fixture.close', args.enabled)
          if (cmd === 'warmup_active') return []
          if (cmd === 'mirror') throw Error('fixture')
          if (['warmup_start', 'warmup_stop'].includes(cmd))
            window.warmupCalls.push([cmd, args])
        },
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} }
    })
    await page.goto(server.resolvedUrls.local[0])
    await page.getByRole('button', { name: 'Account warm-up', exact: true }).click()
    await page.getByText('Extended parameters', { exact: true }).click()
    const closeApp = page.getByLabel('Close the application after the task')
    assert.equal(await closeApp.isChecked(), true)
    await closeApp.uncheck()
    await page.reload()
    await page.getByRole('button', { name: 'Account warm-up', exact: true }).click()
    await page.getByText('Extended parameters', { exact: true }).click()
    assert.equal(await closeApp.isChecked(), false)
    await page.getByLabel('Generate comments through ChatGPT').check()
    await page.getByLabel('API key').fill('offline-key')
    await page.getByLabel('Model', { exact: true }).fill('offline-model')
    await page.getByRole('button', { name: 'Check the generation' }).click()
    await page.getByText('Local imitation response').waitFor()
    await page.getByLabel('Generate comments through ChatGPT').uncheck()
    for (const field of [
      'I like it, %',
      'Follow, %',
      'Conservation, %',
      'Commentary, %',
    ])
      await page.getByLabel(field).fill('0')
    await page.getByLabel('Source').selectOption('search')
    await page.getByLabel('Search topics').fill('fixture')
    await page.getByRole('button', { name: 'Prepare launch' }).click()
    await page.getByRole('button', { name: 'Cancel' }).click()
    assert.equal(await page.evaluate(() => window.warmupCalls.length), 0)
    await page.getByRole('button', { name: 'Prepare launch' }).click()
    await page
      .getByRole('button', { name: 'Allow launch on the phone' })
      .click()
    await page.getByRole('button', { name: 'Stop · fixture' }).click()
    const calls = await page.evaluate(() => window.warmupCalls)
    assert.deepEqual(
      calls.map(([cmd]) => cmd),
      ['create_warmup_assignment', 'warmup_stop'],
    )
    const config = calls[0][1].requests[0].settings
    for (const key of ['like', 'follow', 'save', 'comment'])
      assert.equal(config[key], 0)
    assert.equal(config.browse, 'search')
    assert.equal(config.topic, 'fixture')
    assert.equal(config.close_app, false)
    assert.equal(config.start_at, null)
    await page.getByLabel('Set a launch time').check()
    await page.getByLabel('Time on the Mac').fill('07:42')
    await page.waitForFunction(
      () =>
        JSON.parse(localStorage.getItem('fixture.profile') || '{}')
          .scheduledTime === '07:42',
    )
    await page.reload()
    await page.getByRole('button', { name: 'Account warm-up', exact: true }).click()
    assert.equal(
      await page.getByLabel('Set a launch time').isChecked(),
      true,
    )
    assert.equal(await page.getByLabel('Time on the Mac').inputValue(), '07:42')
    assert.equal(await page.getByLabel('Commentary, %').inputValue(), '0')
    await page.getByText('Scheduling patterns', { exact: true }).click()
    await page.getByLabel('Pattern name').fill('Evening slot')
    await page
      .getByRole('group', { name: 'Template devices' })
      .getByRole('checkbox')
      .check()
    await page.getByRole('button', { name: 'Add a slot' }).click()
    await page
      .getByRole('button', { name: 'Slot parameters 1', exact: true })
      .click()
    await page.getByLabel('I like it, %').fill('17')
    await page.getByRole('button', { name: 'Ready · Slot parameters' }).click()
    await page.getByRole('button', { name: 'Save the template' }).click()
    await page.getByRole('button', { name: 'Evening slot' }).waitFor()
    const plan = await page.evaluate(
      () => JSON.parse(localStorage.getItem('fixture.plans'))[0],
    )
    assert.equal(plan.slots[0].config._source, 'slot')
    assert.equal(plan.slots[0].config.like, 17)
    assert.equal(plan.slots[0].config.chatgpt_settings.system_prompt, '')
    await page.evaluate(() => {
      localStorage.setItem('fixture.mixed', '1')
      localStorage.setItem('fixture.primary', JSON.stringify({ fixture: 3 }))
    })
    await page.reload()
    await page.getByRole('button', { name: 'Account warm-up', exact: true }).click()
    await page.getByLabel('Set a launch time').uncheck()
    await page.locator('form select[required]').selectOption('fixture')
    await page
      .getByRole('group', { name: 'Additional devices' })
      .getByRole('checkbox', { name: 'Extra · B' })
      .check()
    await page.getByLabel('Launch parameters').selectOption('group')
    await page.getByRole('button', { name: 'Prepare launch' }).click()
    const mixed = page.getByRole('dialog', { name: 'Confirm warm-up' })
    assert.equal(
      await mixed
        .getByRole('button', { name: 'Allow launch on the phone' })
        .isDisabled(),
      true,
    )
    assert.match(await mixed.textContent(), /B · device_has_no_group/)
    assert.match(await mixed.textContent(), /31%/)
    await page.getByRole('button', {name: 'Cancel', exact:true}).click()
    await page.getByLabel('Launch parameters').selectOption('custom')
    await page.getByLabel('Warm-up platform').selectOption('threads')
    await page.getByLabel('Repost, %').fill('37')
    await page.getByRole('button', {name:'Prepare launch'}).click()
    const threads = page.getByRole('dialog')
    assert.match(await threads.textContent(), /Threads/)
    assert.match(await threads.textContent(), /reposts 37%/)
    await threads.getByRole('button', {name:'Allow launch on the phone'}).click()
    const threadConfig = await page.evaluate(() => window.warmupCalls.filter(([op]) => op === 'create_warmup_assignment').at(-1)[1].requests[0].settings)
    assert.equal(threadConfig.platform, 'threads')
    assert.equal(threadConfig.package, 'com.instagram.barcelona')
    assert.equal(threadConfig.repost_probable, 37)
    console.log(
      'PASS warmup setup, cancellation, explicit start and stop on mock transport',
    )
  } finally {
    await browser?.close()
    await server.close()
  }
}
check().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
