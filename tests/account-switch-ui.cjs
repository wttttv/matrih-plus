const assert=require('node:assert/strict')
const {chromium}=require('playwright-core')

async function run() {
  const {createServer,preview}=await import('vite')
  const login=process.env.MATRIH_TEST_LOGIN==='1'
  const outDir=process.env.MATRIH_TEST_PACKED_DIST
  const server=outDir?await preview({build:{outDir},preview:{port:0},logLevel:'error'}):
    await createServer({server:{port:0},logLevel:'error'})
  if(!outDir)await server.listen()
  let browser
  try {
    browser=await chromium.launch({executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,headless:true})
    const page=await browser.newPage()
    await page.addInitScript(login=>{
      window.calls=[]
      window.androidUser=10
      let token=null, row
      const accounts=[{id:11,username:'alice',serial:'REAL',package:'fixture.ig.clone'},
        {id:12,username:'other',serial:'B',package:'com.instagram.android'}]
      window.__TAURI_INTERNALS__={
        transformCallback(){return 0},
        async invoke(cmd,args) {
          calls.push({cmd,args})
          switch(cmd) {
            case 'devices':return [{serial:'Fixture._adb-tls-connect._tcp',real_serial:'REAL',state:'device',model:'First'},
              {serial:'B',real_serial:'B',state:'device',model:'Second'}]
            case 'settings':return {}
            case 'task_counts':return [0,0,0,0]
            case 'load_launch_options':return {}
            case 'list_switch_accounts':return args.platform==='instagram'?accounts:[{id:22,username:'threaduser',serial:'REAL',package:'com.instagram.barcelona'}]
            case 'list_warmup_scripts':return [{id:8,name:'Preparation',platform:'generic',enabled:true}]
            case 'preview_account_login':
            case 'preview_switch_account': {
              const selected=args.options.account_id===22?{id:22,username:'threaduser',serial:'REAL',package:'com.instagram.barcelona'}:accounts[0]
              const target={account_id:selected.id,username:selected.username,serial:selected.serial,package:selected.package,android_user:androidUser}
              token={id:'case-'+androidUser,target,options:args.options}
              return {plan:{targets:[target]},token:token.id,issues:{errors:['B: There is no suitable account']}}
            }
            case 'create_account_login':
            case 'create_switch_account':
              if(args.token!==token?.id || token.target.android_user!==androidUser)throw Error('Confirmation is outdated')
              row={id:7,platform:args.options.platform,script:login?'login':'switch_account',serial:'REAL',status:2,package:token.target.package,
                config:login?{login_target:token.target,login_options:token.options}:{switch_target:token.target,switch_options:token.options}}
              return {ids:[7],errors:['B: There is no suitable account']}
            case 'list_tasks_paged':return {data:row?[row]:[],total:row?1:0}
            case 'get_task_params':return row?.config
            case 'warmup_queue_options':return {max_retry_count:3}
          }
        },
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    },login)
    await page.goto(server.resolvedUrls.local[0])
    const dialog=page.getByRole('dialog',{name:login?'Log in to saved accounts':'Switching accounts'})
    const button=name=>dialog.getByRole('button',{name,exact:true})
    await page.getByRole('button',{name:login?'Sign in':'Switch account',exact:true}).click()
    await dialog.getByLabel('Purpose').waitFor()
    assert(await button('Preview').isDisabled())
    await dialog.getByRole('checkbox',{name:/Первое/}).check()
    await dialog.getByLabel('Purpose').selectOption('account')
    await dialog.getByLabel('Account',{exact:true}).selectOption('11')
    assert.equal(await dialog.getByLabel('Packages').inputValue(),'fixture.ig.clone')
    await dialog.getByLabel('Prescription').selectOption('8')
    await button('Preview').click()
    await dialog.getByText(/@alice.*Android 10/).waitFor()
    await dialog.getByLabel('Close the application after verification').uncheck()
    assert(await button('queue up').isDisabled())
    await button('Preview').click()
    await dialog.getByText(/@alice.*Android 10/).waitFor()
    await page.evaluate(()=>{window.androidUser=12})
    await button('queue up').click()
    await dialog.getByRole('alert').getByText(/устарело/).waitFor()
    await button('Preview').click()
    await dialog.getByText(/@alice.*Android 12/).waitFor()
    await button('queue up').click()
    await button('View tasks').waitFor()
    const call=await page.evaluate(cmd=>calls.filter(c=>c.cmd===cmd).at(-1).args,login?'create_account_login':'create_switch_account')
    assert.deepEqual(call.serials,['Fixture._adb-tls-connect._tcp'])
    assert.equal(call.token,'case-12')
    assert.equal(call.options.account_id,11)
    assert.equal(call.options.close_app,false)
    assert.equal(call.options.before_task_custom_script_id,8)
    await button('View tasks').click()
    await page.getByText(login?'Entrance · @alice':'Change the account · @alice',{exact:true}).waitFor()
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    assert.equal(await dialog.getByLabel('Account',{exact:true}).inputValue(),'11')
    assert.equal(await dialog.getByLabel('Packages').inputValue(),'fixture.ig.clone')
    assert(await button('queue up').isDisabled())
    await dialog.getByLabel('Platform').selectOption('threads')
    await dialog.getByLabel('Account',{exact:true}).selectOption('22')
    await button('Preview').click()
    await dialog.getByText(/@threaduser.*Android 12/).waitFor()
    console.log((login?'Standalone login UI':'Standalone switch UI')+': saved account, mDNS, scoped preview, drift, queue, Duplicate and Threads passed')
  }finally {
    await browser?.close()
    if(outDir)await new Promise(resolve=>server.httpServer.close(resolve))
    else await server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
