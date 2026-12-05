const assert = require('node:assert/strict')
const { chromium } = require('playwright-core')

async function test() {
  const { createServer } = await import('vite')
  const server = await createServer({ server: { port: 0 }, logLevel: 'error' })
  await server.listen()
  let browser
  try {
    browser = await chromium.launch({
      executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,
      headless: true,
    })
    const page = await browser.newPage()
    await page.addInitScript(() => {
      const rows = Array.from({ length: 27 }, (_, i) => ({
        id: i + 1,
        username: 'fixture' + (i + 1),
        email: '',
        pwd: '',
        tags: i === 0 ? ['sample'] : [],
        aliases: [],
        platform: i === 1 ? 'threads' : 'instagram',
        device: i < 2 ? 'usb' + i : '',
        status: 0,
        logined: 0,
      }))
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => 1,
        invoke: async (cmd, args) => {
          if (cmd === 'devices') return [0,1].map(i => ({
            serial: 'usb' + i, real_serial: 'usb' + i, model: 'Test phone', state: 'device', usb: true
          }))
          if (cmd === 'profile_history') return [...(window.profilePoints || []), { account: 2, time: 900,
            metrics: { followers: { raw: '0', exact: '0' } } }]
          if (cmd === 'profile_collect') {
            (window.statCalls ||= []).push(args)
            if (args.id === 2) throw 'Phone\'s busy'
            const metrics = {
              posts: { raw: '0', exact: 0 }, followers: { raw: '1,2 тыс.', exact: null },
              following: { raw: '17', exact: 17 },
            }
            window.profilePoints = [{ account: 1, time: 1000, metrics },
              { account: 1, time: 900, metrics: { ...metrics, following: { raw: '21', exact: 21 } } }]
            return 'Saved'
          }
          if (cmd === 'accounts_list') return structuredClone(rows)
          if (cmd === 'accounts_change' && args.action === 'disable')
            for (const a of rows) if (args.ids.includes(a.id)) a.status = 1
          if (cmd === 'accounts_export_destination') return 'fixture'
          if (cmd === 'accounts_save_workbook') window.output = args.bytes
        },
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} }
    })
    await page.goto(server.resolvedUrls.local[0])
    await page.getByRole('button', { name: 'Accounts', exact: true }).click()
    const add = page.getByRole('button', { name: 'Add account', exact: true })
    await add.click()
    const modal = page.getByRole('dialog', { name: 'Add account', exact: true })
    await modal.getByLabel('Username', { exact: true }).waitFor()
    assert.equal(await modal.getByLabel('Username', { exact: true }).evaluate(input => input === document.activeElement), true)
    await page.keyboard.press('Shift+Tab')
    assert.equal(await modal.getByRole('button', { name: 'Close', exact: true }).evaluate(button => button === document.activeElement), true)
    await page.keyboard.press('Escape')
    await modal.waitFor({ state: 'hidden' })
    assert.equal(await add.evaluate(button => button === document.activeElement), true)
    assert.equal(await page.locator('html').getAttribute('lang'), 'en')
    await page.getByLabel('Select this page').check()
    await page.getByRole('button', { name: 'Choose all (27)' }).click()
    await page.getByRole('button', { name: 'Disable', exact: true }).click()
    await page.getByRole('button', { name: 'Next', exact: true }).click()
    await page.getByRole('button', { name: 'fixture27', exact: true }).waitFor()
    assert.equal(
      await page.getByRole('button', { name: 'Disabled', exact: true }).count(),
      7,
    )
    await page.getByLabel('Search', { exact: true }).fill('sample')
    await page.getByRole('button', { name: 'fixture1', exact: true }).waitFor()
    assert.equal(await page.locator('tbody tr').count(), 1)
    await page.getByRole('button', { name: 'Export', exact: true }).click()
    await page.waitForFunction(() => window.output?.length > 0)
    const count = await page.evaluate(async () => {
      const { decodeAccounts } = await import('/src/accountWorkbook.js')
      return (await decodeAccounts(window.output)).length
    })
    assert.equal(count, 27)
    await page.getByRole('button', { name: 'Analytics', exact: true }).click()
    await page.getByText('Import XLSX snapshot').waitFor()
    await page.getByRole('button', { name: 'Select all profiles' }).click()
    await page.getByRole('button', { name: 'Collect from the phone (27)' }).click()
    await page.getByText('Phone\'s busy', {exact:true}).waitFor()
    const threads = page.locator('article').filter({hasText: 'Threads · @fixture2'})
    await threads.getByText('Followers · 0', {exact:true}).waitFor()
    assert.equal(await threads.getByText('Publications', {exact:true}).count(), 0)
    await page.getByText('Following · 17 (-4)', {exact:true}).waitFor()
    await page.getByText('Followers · ≈ 1,2 тыс.', {exact:true}).waitFor()
    assert.equal(await page.evaluate(() => window.statCalls.length), 2)
    assert.equal(await page.getByText('Phone\'s not assigned',{exact:true}).count() >= 25, true)
    console.log(
      'PASS accounts selection, paging, tags, analytics and full XLSX round-trip',
    )
  } finally {
    await browser?.close()
    await server.close()
  }
}
test().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
