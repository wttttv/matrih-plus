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
      window.androidUser = 10
      let frozen, row
      window.__TAURI_INTERNALS__ = {transformCallback(){return 0},async invoke(cmd,args={}) {
        requests.push({cmd,args})
        switch (cmd) {
          case 'devices': return [{serial:'X._adb-tls-connect._tcp',real_serial:'REAL',state:'device',model:'Fixture'}]
          case 'settings': case 'load_launch_options': return {}
          case 'task_counts': return [0,0,0,0]
          case 'list_warmup_scripts': return [{id:8,name:'Preparation',enabled:true}]
          case 'list_switch_accounts': return args.platform==='instagram' ?
            [{id:1,username:'ig_owner',serial:'REAL',package:'fixture.instagram.clone'}] :
            [{id:2,username:'threads_owner',serial:'REAL',package:'com.instagram.barcelona'}]
          case 'preview_profile_actions': {
            const target={account_id:args.options.account_id,username:args.options.platform==='threads'?'threads_owner':'ig_owner',
              serial:'REAL',package:args.options.official_packages[0],android_user:androidUser}
            if (args.previousTarget && args.previousTarget.android_user!==androidUser)
              throw Error('The original purpose has changed. Reassign the account to duplicate.')
            const recipients=[...new Set(args.list.split(/[,\n]/).map(v=>v.trim().replace(/^@/,'').toLowerCase()).filter(Boolean))]
              .filter(v=>v!==target.username && !v.includes('/'))
            frozen={token:'fixture-'+requests.length,plan:{options:args.options,action:args.action,method:args.accessMethod,targets:[target],recipients},
              issues:{errors:args.list.includes('/')?['Wrong name']:[]}}
            return frozen
          }
          case 'create_profile_actions': {
            if (args.token!==frozen.token || frozen.plan.targets[0].android_user!==androidUser) throw Error('Update the preview')
            const {options,action,method,targets,recipients}=frozen.plan
            row={id:4,script:action,serial:'REAL',platform:options.platform,status:2,retry_count:3,package:targets[0].package,
              message:'@alice · Change confirmed',config:{profile_action:{options,action,method,target:targets[0],recipient:recipients[0]}}}
            return {ids:[4],errors:[]}
          }
          case 'list_tasks_paged': return {data:row?[row]:[],total:row?1:0}
          case 'get_task_params': return window.oldRow ? {profile_action:{recipient:0},target_users:['alice']} : row?.config
          case 'warmup_queue_options': return {max_retry_count:3}
          case 'retry_task': row={...row,status:0};return null
        }
      }}
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
      window.unconfirmed=()=>{row={...row,status:4,follow_verification_pending:true}}
    })
    await page.goto(server.resolvedUrls.local[0])
    const title='Follow or unfollow from a list'
    await page.getByRole('button',{name:title,exact:true}).click()
    const dialog=page.getByRole('dialog',{name:title,exact:true})
    const button=name=>dialog.getByRole('button',{name,exact:true})
    const list=dialog.getByLabel('Targeted accounts')
    const action=dialog.getByLabel('Action',{exact:true})
    const method=dialog.getByLabel('Transition')
    const preview=button('Preview'), queue=button('queue up')
    await dialog.getByRole('checkbox',{name:/Фикстура/}).check()
    assert(await preview.isDisabled())
    await dialog.getByLabel('Account',{exact:true}).selectOption('1')
    assert(await preview.isDisabled())
    assert.equal(await method.inputValue(),'search')
    await list.fill('@Alice\nALICE, @bob\n@ig_owner\nhttps://wrong.test')
    await preview.click()
    await dialog.getByText('Goals @alice, @bob').waitFor()
    await dialog.getByText(/@ig_owner.*fixture.instagram.clone.*Android 10/).waitFor()
    await dialog.getByText('Wrong name').waitFor()
    await action.selectOption('unfollow')
    assert(await queue.isDisabled())
    await method.selectOption('direct')
    await dialog.getByLabel('Prescription').selectOption('8')
    await dialog.getByLabel('Continue with a prescient error').check()
    await preview.click()
    await dialog.getByText('Unsubscribing · Instagram · Direct Link').waitFor()
    await page.evaluate(()=>window.androidUser=12)
    await queue.click()
    await dialog.getByRole('alert').getByText(/Обновите предпросмотр/).waitFor()
    await preview.click()
    await dialog.getByText(/Android 12/).waitFor()
    await queue.click()
    await button('View tasks').click()
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    assert.equal(await action.inputValue(),'unfollow')
    assert.equal(await method.inputValue(),'direct')
    assert.equal(await list.inputValue(),'alice')
    assert.equal(await dialog.getByLabel('Prescription').inputValue(),'8')
    assert(await queue.isDisabled())
    await page.evaluate(()=>window.androidUser=14)
    await preview.click()
    await dialog.getByRole('alert').getByText(/Переназначьте аккаунт для дубликата/).waitFor()
    assert(await queue.isDisabled())
    await button('Reassign account').click()
    await preview.click()
    await dialog.getByText(/@ig_owner.*Android 14/).waitFor()
    await dialog.getByLabel('Platform').selectOption('threads')
    await dialog.getByLabel('Account',{exact:true}).selectOption('2')
    await preview.click()
    await dialog.getByText(/@threads_owner.*Android 14/).waitFor()
    await button('Close').click()
    await page.evaluate(()=>window.oldRow=true)
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    await dialog.getByRole('alert').getByText(/выберите способ перехода и аккаунт/).waitFor()
    assert(await preview.isDisabled())
    assert.equal(await list.inputValue(),'alice')
    await button('Close').click()
    const calls=await page.evaluate(()=>requests.filter(e=>e.cmd==='create_profile_actions'))
    assert.equal(calls.length,2)
    assert.equal(calls[1].args.options.before_task_continue_on_error,true)
    console.log('Profile action UI: preview, scope drift, options, both platforms, complete and partial Duplicate passed')
  } catch (error) {
    console.error(error)
    process.exitCode=1
  } finally {
    await browser?.close()
    if (outDir) await new Promise(resolve=>server.httpServer.close(resolve))
    else await server.close()
  }
}

run().catch(error=>{console.error(error);process.exitCode=1})
