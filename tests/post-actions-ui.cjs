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
      window.requests=[]
      window.androidUser=10
      let row, frozen
      window.held=()=>{row={...row,status:4,post_verification_pending:true,retry_count:3}}
      window.__TAURI_INTERNALS__={transformCallback(){return 0},async invoke(cmd,args={}) {
        requests.push({cmd,args})
        switch(cmd) {
          case 'devices': return [{serial:'X._adb-tls-connect._tcp',real_serial:'REAL',state:'device',model:'Fixture'}]
          case 'settings': case 'load_launch_options': return {}
          case 'task_counts': return [0,0,0,0]
          case 'list_warmup_scripts': return [{id:8,name:'Preparation',enabled:true}]
          case 'list_switch_accounts': return args.platform==='instagram' ?
            [{id:1,username:'ig_owner',serial:'REAL',package:'fixture.instagram.clone'}] :
            [{id:2,username:'threads_owner',serial:'REAL',package:'com.instagram.barcelona'}]
          case 'preview_post_actions': {
            const {options, actions, settings, list, previous_target}=args.request
            if(previous_target && previous_target.android_user!==androidUser)throw Error('Reassign your account for a duplicate')
            const target={account_id:options.account_id,username:options.platform==='threads'?'threads_owner':'ig_owner',
              serial:'REAL',package:options.official_packages[0],android_user:androidUser}
            const links=list.split('\n').map(url=>url.trim()).filter(Boolean).map(url=>({url,code:url.split('/').filter(Boolean).at(-1)}))
            frozen={token:'preview-'+requests.length,plan:{options,targets:[target],links,actions,settings},issues:{errors:[]}}
            return frozen
          }
          case 'create_post_actions': {
            if(args.token!==frozen.token || frozen.plan.targets[0].android_user!==androidUser)throw Error('Update the preview')
            const {options,targets,links,actions,settings}=frozen.plan
            const action=actions.includes('comment')?'comment':actions[0]
            row={id:9,script:action,serial:'REAL',platform:options.platform,status:2,retry_count:0,package:targets[0].package,
              message:links[0].url+' • Activity confirmed',config:{post_action:{options,target:targets[0],post:links[0],
                action,view_seconds:settings.view_durations[0],comment:settings.comment_content.split('\n')[0]}}}
            return {ids:[9],errors:[]}
          }
          case 'list_tasks_paged': return {data:row?[row]:[],total:row?1:0}
          case 'get_task_params': return window.oldRow?{post_action:null,target_post_url:'https://instagram.com/p/OLD123/'}:row?.config
          case 'warmup_queue_options': return {max_retry_count:3}
          case 'retry_task': row={...row,status:0,post_verification_pending:false};return null
        }
      }}
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    const title='Post actions'
    await page.getByRole('button',{name:title,exact:true}).click()
    const dialog=page.getByRole('dialog',{name:title,exact:true})
    const button=name=>dialog.getByRole('button',{name,exact:true})
    const preview=button('Preview'), queue=button('queue up')
    const actor=dialog.getByLabel('Executive',{exact:true})
    const links=dialog.getByLabel('References to publications')
    const comment=dialog.getByLabel('Options for comment')
    await dialog.getByRole('checkbox',{name:/Фикстура/}).check()
    await actor.selectOption('1')
    assert.equal(await dialog.getByRole('checkbox',{name:'Repost'}).count(),0)
    assert(await preview.isDisabled())
    await links.fill('https://www.instagram.com/p/ABC123/\nhttps://www.instagram.com/reel/DEF123/')
    await dialog.getByRole('checkbox',{name:'View'}).check()
    await dialog.getByRole('checkbox',{name:'Add a comment'}).check()
    assert(await preview.isDisabled())
    await comment.fill('First ####option\nSecond option')
    await dialog.getByLabel(/^Порядок/).selectOption('sequential')
    await preview.click()
    await dialog.getByText('Instagram: 4 tasks').waitFor()
    await dialog.getByText(/@ig_owner.*fixture.instagram.clone.*Android 10/).waitFor()
    await dialog.getByText('View 10s').waitFor()
    await dialog.getByText('First ####option',{exact:true}).waitFor()
    await dialog.getByText('Consistent selection of comment').waitFor()
    await comment.fill('Exact text')
    assert(await queue.isDisabled())
    await preview.click()
    await page.evaluate(()=>window.androidUser=12)
    await queue.click()
    await dialog.getByRole('alert').getByText(/Обновите предпросмотр/).waitFor()
    await preview.click()
    await dialog.getByText(/Android 12/).waitFor()
    await queue.click()
    await button('View tasks').click()

    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    assert.equal(await comment.inputValue(),'Exact text')
    assert.equal(await links.inputValue(),'https://www.instagram.com/p/ABC123/')
    await page.evaluate(()=>window.androidUser=14)
    await preview.click()
    await dialog.getByRole('alert').getByText(/Переназначьте аккаунт/).waitFor()
    assert(await queue.isDisabled())
    await button('Reassign account').click()
    await preview.click()
    await dialog.getByText(/@ig_owner.*Android 14/).waitFor()
    await dialog.getByLabel('Platform').selectOption('threads')
    await actor.selectOption('2')
    await links.fill('https://www.threads.com/t/ABC123/')
    await dialog.getByRole('checkbox',{name:'Repost'}).check()
    await preview.click()
    await dialog.getByText(/@threads_owner.*Android 14/).waitFor()
    await dialog.getByText('Threads · 2 tasks').waitFor()
    await button('Close').click()

    await page.evaluate(()=>window.oldRow=true)
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    await dialog.getByRole('alert').getByText(/В старой задаче отсутствует/).waitFor()
    assert(await preview.isDisabled())
    assert.equal(await links.inputValue(),'https://instagram.com/p/OLD123/')
    await button('Close').click()
    const creates=await page.evaluate(()=>requests.filter(event=>event.cmd==='create_post_actions'))
    assert.equal(creates.length,2)
    assert.equal(creates[1].args.request.settings.comment_content,'Exact text')
    await page.evaluate(()=>window.held())
    await page.getByRole('button',{name:'Refresh',exact:true}).click()
    const check=page.getByRole('button',{name:'Verify result',exact:true})
    assert(await check.isEnabled())
    await check.click()
    await page.waitForFunction(()=>requests.some(event=>event.cmd==='retry_task'&&event.args.id===9))
    const retries=await page.evaluate(()=>requests.filter(event=>event.cmd==='retry_task'))
    assert.equal(retries.length,1)
    console.log('Post Actions Chromium: IG and Threads scopes, preview invalidation, stale scope, exact Duplicate and legacy Duplicate passed')
  } finally {
    await browser?.close()
    if (outDir) await new Promise((resolve,reject)=>server.httpServer.close(error=>error?reject(error):resolve()))
    else await server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
