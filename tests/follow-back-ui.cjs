const assert=require('node:assert/strict')
const {chromium}=require('playwright-core')

async function run() {
  const {createServer,preview}=await import('vite')
  const outDir=process.env.MATRIH_TEST_PACKED_DIST
  const server=outDir ? await preview({build:{outDir},preview:{port:0},logLevel:'error'}) :
    await createServer({server:{port:0},logLevel:'error'})
  if(!outDir)await server.listen()
  let browser
  try {
    browser=await chromium.launch({executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,headless:true})
    const page=await browser.newPage()
    page.setDefaultTimeout(8000)
    await page.addInitScript(()=>{
      window.requests=[]
      window.androidUser=10
      let proof, row, saved={max_follow_count:20,enable_send_message:false,message_content:'',insert_emoji:false}
      window.__TAURI_INTERNALS__={transformCallback(){return 0},async invoke(cmd,args={}) {
        requests.push({cmd,args})
        switch(cmd) {
          case 'devices':return[{serial:'X._adb-tls-connect._tcp',real_serial:'REAL',state:'device',model:'Test'}]
          case 'settings':case 'load_launch_options':return {}
          case 'task_counts':return [0,0,0,0]
          case 'load_follow_back_settings':return saved
          case 'save_follow_back_settings':saved={...args.settings};return null
          case 'list_switch_accounts':return args.platform==='instagram'?
            [{id:1,username:'owner',serial:'REAL',package:'fixture.instagram.clone'}]:
            [{id:2,username:'threadsowner',serial:'REAL',package:'com.instagram.barcelona'}]
          case 'list_warmup_scripts':return []
          case 'preview_follow_back': {
            const target={account_id:args.options.account_id,username:args.options.platform==='threads'?'threadsowner':'owner',
              serial:'REAL',package:args.options.official_packages[0],android_user:androidUser}
            proof={id:'proof-'+androidUser,target,settings:args.settings}
            return {token:proof.id,plan:{targets:[target],settings:args.settings},issues:{errors:[]}}
          }
          case 'create_follow_back': {
            if(proof.id!==args.token || proof.target.android_user!==androidUser)throw Error('Update the preview')
            row={id:4,script:'follow_back',serial:'REAL',platform:args.options.platform,status:4,follow_verification_pending:true,
              retry_count:9,package:proof.target.package,message:'The outcome of the action is unknown',config:{follow_back_target:proof.target,
                follow_back_options:args.options,follow_back_settings:{...args.settings}}}
            return {ids:[4],errors:[]}
          }
          case 'list_tasks_paged':return {data:row?[row]:[],total:row?1:0}
          case 'get_task_params':return window.partialSnapshot ? {...row?.config,follow_back_settings:{max_follow_count:6}} : row?.config
          case 'warmup_queue_options':return {max_retry_count:3}
          case 'retry_task':row={...row,status:0};return null
        }
      }}
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    await page.getByRole('button',{name:'Follow back',exact:true}).click()
    const dialog=page.getByRole('dialog',{name:'Follow back'})
    const button=name=>dialog.getByRole('button',{name,exact:true})
    const limit=dialog.getByLabel('Limit of attempts on the account')
    await dialog.getByRole('checkbox',{name:/Тест/}).check()
    await dialog.getByLabel('Purpose').selectOption('account')
    await dialog.getByLabel('Account',{exact:true}).selectOption('1')
    assert.equal(await limit.inputValue(),'20')
    await limit.fill('5')
    await dialog.getByLabel('Send a message after a new follow').check()
    assert(await button('Preview').isDisabled())
    const payload='Hey.\n###\nI\'ll talk to you'
    await dialog.getByLabel('Text of the communication').fill(payload)
    await dialog.getByLabel('Add an emoji').check()
    await button('Preview').click()
    await dialog.getByText(/@owner.*fixture.instagram.clone.*Android 10/).waitFor()
    await limit.fill('6')
    assert(await button('queue up').isDisabled())
    await button('Preview').click()
    await dialog.getByText(/До 6 попыток/).waitFor()
    await page.evaluate(()=>androidUser=12)
    await button('queue up').click()
    await dialog.getByRole('alert').getByText(/Обновите предпросмотр/).waitFor()
    await button('Preview').click()
    await dialog.getByText(/Android 12/).waitFor()
    await button('queue up').click()
    await button('View tasks').click()
    const verify=page.getByRole('button',{name:'Verify result',exact:true})
    await verify.click()
    const events=await page.evaluate(()=>requests.filter(e=>e.cmd==='retry_task'||e.cmd==='create_follow_back'))
    assert.deepEqual(events.at(-1).args,{id:4,serial:'REAL'})
    assert.deepEqual(events.at(-2).args.settings,{enable_send_message:true,message_content:payload,insert_emoji:true,max_follow_count:6})
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    assert.equal(await dialog.getByLabel('Text of the communication').inputValue(),payload)
    assert.equal(await limit.inputValue(),'6')
    assert(await button('queue up').isDisabled())
    await dialog.getByLabel('Platform').selectOption('threads')
    await dialog.getByLabel('Account',{exact:true}).selectOption('2')
    await button('Preview').click()
    await dialog.getByText(/@threadsowner.*Android 12/).waitFor()
    await button('Close').click()
    const savesBefore=await page.evaluate(()=>requests.filter(e=>e.cmd==='save_follow_back_settings').length)
    await page.evaluate(()=>window.partialSnapshot=true)
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    await dialog.getByText(/В старой задаче сохранены не все настройки/).waitFor()
    assert.equal(await limit.inputValue(),'6')
    assert(await button('Preview').isDisabled())
    assert(await button('queue up').isDisabled())
    await dialog.getByLabel('Confirm these settings for the duplicate').check()
    await button('Preview').click()
    await dialog.getByText(/@owner.*Android 12/).waitFor()
    const legacy=await page.evaluate(()=>({
      preview:requests.filter(e=>e.cmd==='preview_follow_back').at(-1).args.settings,
      saved:requests.filter(e=>e.cmd==='save_follow_back_settings').length,
      create:requests.filter(e=>e.cmd==='create_follow_back').length,
    }))
    assert.deepEqual(legacy.preview,{enable_send_message:false,message_content:'',insert_emoji:false,max_follow_count:6})
    assert.equal(legacy.saved,savesBefore)
    assert.equal(legacy.create,2)
    console.log('Follow-back UI: both platforms, limit, message, preview invalidation, scope drift, readback at cap and complete/partial Duplicate passed')
  } finally {
    await browser?.close()
    await new Promise(resolve=>server.httpServer.close(resolve))
  }
}

run().catch(error=>{console.error(error);process.exitCode=1})
