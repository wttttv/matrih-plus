const { chromium } = require('playwright-core')
const assert = require('node:assert/strict')

async function run() {
  const { createServer, preview } = await import('vite')
  const packed = process.env.MATRIH_TEST_PACKED_DIST
  const server = packed
    ? await preview({build:{outDir:packed},preview:{port:0},logLevel:'error'})
    : await createServer({server:{port:0},logLevel:'error'})
  if (!packed) await server.listen()
  let browser
  try {
    browser = await chromium.launch({executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,headless:true})
    const page = await browser.newPage()
    await page.addInitScript(() => {
      window.calls = []
      window.missing = false
      window.partial = false
      window.uncertainView = false
      const archived = {
        script:'boost_comment',platform:'threads',serial:'old-tcp',id:41,status:3,
        package:'com.fixture.clone',config:{source:'api',username:'archivedowner',target_comment_urls:'https://threads.net/t/Archived1/?comment_id=321',
          enable_like_comment:true,enable_reply_comment:false,reply_order:'sequential'},
      }
      const callbacks = []
      window.__TAURI_INTERNALS__ = {
        transformCallback(fn) { return callbacks.push(fn) - 1 },
        async invoke(cmd,args) {
          calls.push({cmd,args})
          if (cmd==='devices') return [{serial:'old-tcp',real_serial:'A',model:'Fixture A',state:'device',usb:true}]
          if (cmd==='load_launch_options') return {officialPackagesByPlatform:{},clonePackagePrefixByPlatform:{}}
          if (cmd==='load_boost_comment_settings') return JSON.parse(localStorage.getItem('fixture.boost') ?? '{}')
          if (cmd==='save_boost_comment_settings') localStorage.setItem('fixture.boost',JSON.stringify(args.settings))
          if (cmd==='preview_boost_comment_assignment') return {
            targets: missing?[]:[{serial:'A',package:null,username:null}], android_users:{A:'10'},
            issues:{unavailable_devices:missing?['A']:[],failed_devices:[],failure_reasons:[]},
          }
          if (cmd==='create_boost_comment_assignment') {
            return {ids:[18],unavailable_devices:[],failed_devices:partial?['B']:[],failure_reasons:[]}
          }
          if (cmd==='list_tasks_paged') return {data:[uncertainView
            ? {...archived,id:82,status:4,attempt_token:'held',comment_action_committed:true}
            : archived],total:1}
          if (cmd==='warmup_task_config') return archived.config
          if (cmd==='warmup_queue_options') return {max_retry_count:3}
          if (cmd==='settings') return {}
          if (cmd==='list_warmup_scripts') return []
          if (cmd==='task_counts') return [0,0,0,1]
          if (cmd==='pending_feed_approvals') return []
        },
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    const open = platform => page.getByRole('button',{name:'Action with comments '+platform,exact:true}).click()
    const dialog = page.locator('dialog[aria-labelledby="boost-comments-title"]')
    await open('Instagram')
    assert.equal(await dialog.getByLabel('References').inputValue(),'')
    await dialog.getByRole('button',{name:'Run',exact:true}).click({force:true}).catch(()=>{})
    const device = dialog.getByRole('checkbox',{name:'Fixture A'})
    await device.check()
    const runButton = dialog.getByRole('button',{name:'Run',exact:true})
    await runButton.click()
    await dialog.getByText('Add at least one link').waitFor()
    const links=dialog.getByLabel('References')
    await links.fill('https://instagram.com/p/Example1/?tracking=9\nhttps://instagram.com/p/Example2/?%63omment_id=83\nhttps://instagram.com/p/Example3/comment/123/%2e%2e/%2e%2e')
    await runButton.click()
    await dialog.getByText('Choose a like or an answer').waitFor()
    await dialog.getByRole('checkbox',{name:'Like it. Like it'}).check()
    await dialog.getByRole('checkbox',{name:'Answer',exact:true}).check()
    assert.match(await dialog.getByLabel('Options for response').inputValue(), /Great point!/)
    await dialog.getByLabel('Options for response').fill('First\nSecond')
    await page.evaluate(() => { window.missing=true })
    await runButton.click()
    await dialog.getByText('Unavailable:',{exact:false}).waitFor()
    assert.equal(await page.evaluate(() => calls.filter(call=>call.cmd==='create_boost_comment_assignment').length),0)
    await page.evaluate(() => { window.missing=false;window.partial=true })
    await runButton.click()
    await dialog.getByText('Mistake:',{exact:false}).waitFor()
    assert.equal(await runButton.isDisabled(),true)
    const create = await page.evaluate(() => calls.filter(call=>call.cmd==='create_boost_comment_assignment'))
    assert.deepEqual(create.map(call=>call.args.context.serials),[['A']])
    assert.equal(create[0].args.settings.target_comment_urls,
      'https://instagram.com/p/Example1/\nhttps://instagram.com/p/Example2/?%63omment_id=83\nhttps://instagram.com/p/Example3/comment/123/%2e%2e/%2e%2e')
    assert.equal(create[0].args.settings.reply_contents,'First\nSecond')
    assert.deepEqual(create[0].args.expectedAndroidUsers,{A:'10'})
    await dialog.getByRole('button',{name:'Close',exact:true}).click()
    await open('Threads')
    assert.equal(await dialog.getByLabel('Options for response').inputValue(),'First\nSecond')
    await dialog.getByRole('button',{name:'Close',exact:true}).click()
    await page.getByRole('button',{name:'Tasks',exact:true}).first().click()
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    assert.equal(await dialog.getByLabel('References').inputValue(),'https://threads.net/t/Archived1/?comment_id=321')
    assert.equal(await dialog.getByRole('checkbox',{name:'Like it. Like it'}).isChecked(),true)
    assert.equal(await dialog.getByRole('checkbox',{name:'Answer',exact:true}).isChecked(),false)
    assert.equal(await dialog.getByRole('checkbox',{name:'Fixture A'}).isChecked(),true)
    assert.equal(await dialog.getByLabel('Threads packages').inputValue(),'com.fixture.clone')
    await dialog.getByText('Task account: @archivedowner').waitFor()
    await dialog.getByRole('button',{name:'Preview',exact:true}).click()
    const last = await page.evaluate(()=>calls.filter(call=>call.cmd==='preview_boost_comment_assignment').at(-1))
    assert.equal(last.args.fixedUsername,'archivedowner')
    await dialog.getByRole('button',{name:'Close',exact:true}).click()
    await page.getByRole('button',{name:'Devices',exact:true}).first().click()
    await page.evaluate(() => { window.uncertainView=true })
    await page.getByRole('button',{name:'Tasks',exact:true}).first().click()
    await page.getByRole('button',{name:'Confirm action',exact:true}).click()
    await page.locator('dialog[open]').getByRole('button',{name:'Confirm action',exact:true}).click()
    await page.waitForFunction(() => calls.some(call=>call.cmd==='resolve_boost_comment'))
    const result=await page.evaluate(()=>calls.find(call=>call.cmd==='resolve_boost_comment').args)
    assert.deepEqual(result,{id:82,token:'held',confirmed:true})
    console.log('Selected comments UI: validation, snapshot, partial creation, saved profile, and duplication passed')
  } finally {
    await browser?.close()
    if (packed) await new Promise(resolve=>server.httpServer.close(resolve))
    else await server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
