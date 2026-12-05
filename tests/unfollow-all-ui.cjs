const assert = require('node:assert/strict')
const {chromium} = require('playwright-core')

async function run() {
  const {createServer,preview} = await import('vite')
  const outDir = process.env.MATRIH_TEST_PACKED_DIST
  const server = outDir ? await preview({build:{outDir},preview:{port:0},logLevel:'error'}) :
    await createServer({server:{port:0},logLevel:'error'})
  if (!outDir) await server.listen()
  let browser
  try {
    browser = await chromium.launch({executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,headless:true})
    const page = await browser.newPage()
    page.setDefaultTimeout(8000)
    await page.addInitScript(()=>{
      window.requests = []
      window.scanMode='full'
      let row, finishLate
      window.__TAURI_INTERNALS__ = {transformCallback(){return 0},async invoke(cmd,args={}) {
        requests.push({cmd,args})
        switch (cmd) {
          case 'devices': return [{serial:'X._adb-tls-connect._tcp',real_serial:'REAL',state:'device',model:'Fixture'}]
          case 'settings': case 'load_launch_options': return {}
          case 'task_counts': return [0,0,0,0]
          case 'list_warmup_scripts': return []
          case 'list_switch_accounts': return args.platform==='instagram' ?
            [{id:1,username:'ig_owner',serial:'REAL',package:'fixture.instagram.clone'}] :
            [{id:2,username:'th_owner',serial:'REAL',package:'com.instagram.barcelona'}]
          case 'preview_unfollow_all': {
            const {options,max_unfollow_count:cap}=args.request
            const target={account_id:options.account_id,username:options.platform==='threads'?'th_owner':'ig_owner',
              serial:'REAL',package:options.official_packages[0],android_user:10}
            const complete=scanMode!=='partial'
            const names=scanMode==='empty'?[]:complete?['zoe','alice']:['zoe']
            const task_count=complete?Math.min(names.length,cap||names.length):0
            const result={target,snapshot:{complete,names,total:scanMode==='empty'?0:2,
              reason:complete?null:'It was not possible to confirm the completeness of the follow list'},task_count,
              token:task_count?'confirmed-list':null}
            if(scanMode==='late') return new Promise(resolve=>{finishLate=()=>resolve(result)})
            return result
          }
          case 'stop_unfollow_all_scan': finishLate?.();return null
          case 'create_unfollow_all': {
            if(args.token!=='confirmed-list')throw Error('I need a confirmed list')
            row={id:4,serial:'REAL',script:'unfollow',platform:'threads',status:0,retry_count:0,
              package:'com.instagram.barcelona',config:{unfollow_all_batch:'batch'}}
            return {ids:[4]}
          }
          case 'cancel_warmup_task': row={...row,status:3};return null
          case 'warmup_queue_options': return {max_retry_count:3}
          case 'list_tasks_paged': return {data:row?[row]:[],total:row?1:0}
        }
      }}
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    const title='Unfollow everyone'
    await page.getByRole('button',{name:title,exact:true}).click()
    const dialog=page.getByRole('dialog',{name:title,exact:true})
    const button=name=>dialog.getByRole('button',{name,exact:true})
    const previewButton=button('Preview'), queue=button('queue up')
    await dialog.getByRole('checkbox',{name:/Фикстура/}).check()
    assert(await previewButton.isDisabled())
    await dialog.getByLabel('Account',{exact:true}).selectOption('1')
    await page.evaluate(()=>window.scanMode='partial')
    await previewButton.click()
    await dialog.getByText(/Прочитано 1 из 2/).waitFor()
    await dialog.getByText(/@ig_owner.*fixture.instagram.clone.*Android 10/).waitFor()
    assert(await queue.isDisabled())
    await page.evaluate(()=>window.scanMode='empty')
    await previewButton.click()
    await dialog.getByText('No subscriptions.').waitFor()
    assert(await queue.isDisabled())
    await page.evaluate(()=>window.scanMode='late')
    await previewButton.click()
    await button('Stop collecting').click()
    await dialog.getByRole('alert').getByText('Gathering stopped').waitFor()
    await previewButton.waitFor()
    assert(await queue.isDisabled())
    assert.equal(await dialog.getByText(/@ig_owner.*Android 10/).count(),0)
    await page.evaluate(()=>window.scanMode='full')
    await dialog.getByLabel('Platform').selectOption('threads')
    await dialog.getByLabel('Account',{exact:true}).selectOption('2')
    await dialog.getByLabel(/Максимум отписок/).fill('1')
    await previewButton.click()
    await dialog.getByText('@alice · off-limits').waitFor()
    await dialog.getByText(/Задач после подтверждения.*1 из 2/).waitFor()
    await dialog.getByText(/@th_owner.*com.instagram.barcelona.*Android 10/).waitFor()
    await dialog.getByLabel(/Максимум отписок/).fill('2')
    assert(await queue.isDisabled())
    await dialog.getByLabel(/Максимум отписок/).fill('1')
    await previewButton.click()
    await dialog.getByText('@alice · off-limits').waitFor()
    await queue.click()
    await button('View tasks').click()
    await page.getByRole('button',{name:'Stop batch',exact:true}).click()
    const calls=await page.evaluate(()=>requests.filter(e=>['create_unfollow_all','stop_unfollow_all_scan','cancel_warmup_task'].includes(e.cmd)))
    assert.deepEqual(calls.map(call=>call.cmd),['stop_unfollow_all_scan','create_unfollow_all','cancel_warmup_task'])
    assert.equal(calls[1].args.request.max_unfollow_count,1)
    assert.equal(calls[1].args.request.options.account_id,2)
    assert.equal(calls[2].args.id,4)
    console.log('Unfollow all UI: exact scope, partial, empty, Stop with late reply, cap, confirmation and queue Stop passed')
  } finally {
    await browser?.close()
    if (outDir) await new Promise(resolve=>server.httpServer.close(resolve))
    else await server.close()
  }
}

run().catch(error=>{console.error(error);process.exitCode=1})
