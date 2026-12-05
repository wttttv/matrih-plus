const { chromium } = require('playwright-core')
const assert = require('node:assert/strict')

async function run() {
  const { createServer, preview } = await import('vite')
  const dist=process.env.MATRIH_TEST_PACKED_DIST
  const server=dist ? await preview({build:{outDir:dist},preview:{port:0},logLevel:'error'})
    : await createServer({server:{port:0},logLevel:'error'})
  if(!dist) await server.listen()
  let browser
  try {
    browser=await chromium.launch({executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,headless:true})
    const page=await browser.newPage()
    await page.addInitScript(()=>{
      window.calls=[]
      window.androidUser='10'
      window.held=false
      window.partial=true
      const savedRow={id:42,script:'message',platform:'threads',serial:'old-link',package:'com.fixture.threadclone',
        status:3,config:{target_users:['former'],message_content:'Old body\nTwo lines',username:'savedowner',source:'api',close_app:false}}
      const callbacks=[]
      window.__TAURI_INTERNALS__={
        transformCallback(fn){return callbacks.push(fn)-1},
        async invoke(cmd,args){
          calls.push({cmd,args})
          if(cmd==='devices')return [{serial:'old-link',real_serial:'A',model:'Fixture A',state:'device',usb:true}]
          if(cmd==='load_launch_options')return {officialPackagesByPlatform:{},clonePackagePrefixByPlatform:{}}
          if(cmd==='list_warmup_scripts')return []
          if(cmd==='load_threads_message_settings')return JSON.parse(localStorage.getItem('fixture.dm')??'{}')
          if(cmd==='save_threads_message_settings')localStorage.setItem('fixture.dm',JSON.stringify(args.settings))
          if(cmd==='import_threads_message_targets')return 'filefirst\nfilesecond'
          if(cmd==='preview_threads_message'){
            const users=args.settings.target_users.split(/[\n,]/).map(u=>u.trim().replace(/^@/,'').toLowerCase()).filter(Boolean)
            const recipients=[...new Set(users.filter(u=>/^[a-z0-9._]+$/.test(u)))]
            if(args.settings.recipient_file)recipients.reverse()
            return {recipients,message:args.settings.message_content.trim(),duplicates:users.length-new Set(users).size,
              invalid:users.filter(u=>!recipients.includes(u)),android_users:{A:androidUser},
              targets:recipients.map(recipient=>({recipient,serial:'A',package:args.context.packages[0],username:args.fixedUsername})),
              issues:{unavailable_devices:[],failed_devices:[],failure_reasons:[]}}
          }
          if(cmd==='create_threads_message')return {ids:[51],failed_devices:partial?['B']:[],failure_reasons:[],unavailable_devices:[]}
          if(cmd==='list_tasks_paged')return {data:[held?{...savedRow,id:99,status:4,attempt_token:'hold',threads_dm_committed:true}:savedRow],total:1}
          if(cmd==='warmup_task_config')return savedRow.config
          if(cmd==='warmup_queue_options')return {max_retry_count:3}
          if(cmd==='settings')return {}
          if(cmd==='task_counts')return [0,0,0,1]
          if(cmd==='pending_feed_approvals')return []
          if(cmd==='assistant_status')return {configured:true}
          if(cmd==='assistant_settings')return {}
          if(cmd==='ai_compose')return {items:['Generated\nSecond paragraph'],warnings:[]}
        },
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    const open = () => page.getByRole('button',{name:'Threads direct messages',exact:true}).click()
    const dialog=page.locator('dialog[aria-labelledby="threads-messages-title"]')
    await open()
    await dialog.getByRole('checkbox',{name:'Fixture A'}).check()
    const recipient=dialog.getByLabel('Recipients')
    const message=dialog.getByLabel('Text of the communication')
    const previewBtn=dialog.getByRole('button',{name:'Preview',exact:true})
    const runBtn=dialog.getByRole('button',{name:'Run',exact:true})
    assert.equal(await recipient.inputValue(),'')
    assert.equal(await message.inputValue(),'')
    assert.equal(await runBtn.isDisabled(),true)
    await previewBtn.click()
    await dialog.getByText('Indicate the recipients and the text of the message').waitFor()
    await recipient.fill(' @Alice, Alice\n bob, bad input')
    await dialog.getByRole('button',{name:'Prepare a message with AI'}).click()
    const assistant=page.getByRole('dialog').filter({has:page.getByRole('button',{name:'Create text',exact:true})})
    await assistant.getByLabel('Task').fill('write down')
    await assistant.getByRole('button',{name:'Create text',exact:true}).click()
    await assistant.getByRole('button',{name:'Use it',exact:true}).click()
    assert.equal(await message.inputValue(),'Generated\nSecond paragraph')
    await message.fill('  One\nTwo  ')
    await previewBtn.click()
    await dialog.getByText('Recipients: 2').waitFor()
    await dialog.getByText('Repeats on the list: 1').waitFor()
    await dialog.getByText(/^@alice\s*·/).waitFor()
    assert.equal(await page.evaluate(()=>calls.filter(({cmd})=>cmd==='create_threads_message').length),0)
    await page.evaluate(()=>{window.androidUser='12'})
    await runBtn.click()
    await dialog.getByText('The assignments have changed. Check the updated preview.').waitFor()
    assert.equal(await page.evaluate(()=>calls.filter(({cmd})=>cmd==='create_threads_message').length),0)
    await runBtn.click()
    await dialog.getByText('Mistake:',{exact:false}).waitFor()
    assert.equal(await runBtn.isDisabled(),true)
    const create=await page.evaluate(()=>calls.find(({cmd})=>cmd==='create_threads_message').args)
    assert.equal(create.settings.message_content,'  One\nTwo  ')
    assert.deepEqual(create.expected.map(item=>item.recipient),['alice','bob'])
    assert.deepEqual(create.expectedAndroidUsers,{A:'12'})
    await dialog.getByRole('button',{name:'Close',exact:true}).click()
    await open()
    assert.equal(await message.inputValue(),'  One\nTwo  ')
    await dialog.getByRole('button',{name:'Download the list from the file'}).click()
    assert.equal(await recipient.inputValue(),'filefirst\nfilesecond')
    await dialog.getByRole('checkbox',{name:'Fixture A'}).check()
    await previewBtn.click()
    await dialog.getByText(/^@filesecond\s*·/).waitFor()
    const imported=await page.evaluate(()=>calls.filter(({cmd})=>cmd==='preview_threads_message').at(-1).args)
    assert.equal(imported.settings.recipient_file,true)
    await dialog.getByRole('button',{name:'Close',exact:true}).click()
    await open()
    assert.equal(await recipient.inputValue(),'filefirst\nfilesecond')
    await dialog.getByText('The list is downloaded from the file.').waitFor()
    await dialog.getByRole('checkbox',{name:'Fixture A'}).check()
    await previewBtn.click()
    await dialog.getByText(/^@filesecond\s*·/).waitFor()
    assert.equal(await page.evaluate(()=>calls.filter(({cmd})=>cmd==='preview_threads_message').at(-1).args.settings.recipient_file),true)
    await recipient.fill('filefirst\nfilesecond\nfilethird')
    await previewBtn.click()
    await dialog.getByText(/^@filethird\s*·/).waitFor()
    assert.equal(await page.evaluate(()=>calls.filter(({cmd})=>cmd==='preview_threads_message').at(-1).args.settings.recipient_file),false)
    await dialog.getByRole('button',{name:'Close',exact:true}).click()
    await page.getByRole('button',{name:'Tasks',exact:true}).first().click()
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    assert.equal(await recipient.inputValue(),'former')
    assert.equal(await message.inputValue(),'Old body\nTwo lines')
    assert.equal(await dialog.getByLabel('Threads packages').inputValue(),'com.fixture.threadclone')
    await dialog.getByText('Task account: @savedowner').waitFor()
    await dialog.getByRole('button',{name:'Close',exact:true}).click()
    await page.getByRole('button',{name:'Devices',exact:true}).first().click()
    await page.evaluate(()=>{window.held=true})
    await page.getByRole('button',{name:'Tasks',exact:true}).first().click()
    await page.getByRole('button',{name:'Confirm delivery',exact:true}).click()
    await page.locator('dialog[open]').getByRole('button',{name:'Confirm delivery',exact:true}).click()
    await page.waitForFunction(()=>calls.some(({cmd})=>cmd==='resolve_threads_message'))
    const resolution=await page.evaluate(()=>calls.find(({cmd})=>cmd==='resolve_threads_message').args)
    assert.deepEqual(resolution,{id:99,token:'hold',confirmed:true})
    console.log('Threads DM UI: defaults, AI field, file import, dirty preview, partial result, copy and resolution passed')
  } finally {
    await browser?.close()
    if(dist)await new Promise(resolve=>server.httpServer.close(resolve))
    else await server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
