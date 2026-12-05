const assert = require('node:assert/strict')
const { chromium } = require('playwright-core')

async function run() {
  const { createServer, preview } = await import('vite')
  const outDir = process.env.MATRIH_TEST_PACKED_DIST
  const server = outDir ? await preview({build:{outDir},preview:{port:0},logLevel:'error'}) :
    await createServer({server:{port:0},logLevel:'error'})
  if (!outDir) await server.listen()
  let browser
  try {
    browser = await chromium.launch({executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,headless:true})
    const page = await browser.newPage()
    page.setDefaultTimeout(7500)
    await page.addInitScript(() => {
      window.calls=[]
      window.androidUser=10
      let dataset, entries, frozen, row, saved
      window.holdCampaign=()=>{row={...row,status:4,retry_count:3}}
      window.reviewCampaign=()=>{row={...row,status:4,retry_count:0,config:{...row.config,campaign_review:'open'}}}
      window.partialCampaign=()=>{
        const job=structuredClone(row.config.campaign)
        job.settings.post_settings={max_posts_count:6}
        delete job.options.close_app
        row={...row,config:{campaign:job}}
      }
      window.__TAURI_INTERNALS__={transformCallback(){return 0},async invoke(command,args={}) {
        calls.push({command,args})
        switch(command) {
          case 'devices': return [{serial:'A._adb-tls-connect._tcp',real_serial:'REAL',state:'device',model:'Fixture'}]
          case 'settings': case 'load_launch_options': return {}
          case 'load_super_marketing_settings': return saved ?? {}
          case 'save_super_marketing_settings': saved=args.settings;return null
          case 'task_counts': return [0,0,0,0]
          case 'list_warmup_scripts': case 'get_devices_without_bound_accounts': return []
          case 'list_switch_accounts': return [{id:1,username:'owner',serial:'REAL',
            package:args.platform==='threads'?'com.instagram.barcelona':'com.instagram.android'}]
          case 'list_super_marketing_datasets': return dataset?.data_type===args.dataType?[dataset]:[]
          case 'get_super_marketing_dataset': return {dataset,entries}
          case 'import_super_marketing_dataset': {
            const input=args.request.raw_text.trim().split('\n')
            const rejections=input.flatMap((value,index)=>value==='bad name'?[{line:index+1,value,reason:'invalid_profile'}]:[])
            entries=input.filter(value=>value!=='bad name').map((value,index)=>({id:index+1,value,consumed:false}))
            dataset={id:1,data_type:args.request.data_type,strategy:args.request.strategy,label:args.request.label,
              total:entries.length,available:entries.length,consumed:0}
            return {dataset:entries.length?dataset:null,summary:{inserted:entries.length,duplicates:0,invalid:rejections.length,skipped_empty:0,rejections}}
          }
          case 'preview_super_marketing': {
            const launch=args.launch
            if(launch.previous_target && launch.previous_target.android_user!==androidUser)throw Error('Update assignment')
            const target={account_id:1,username:'owner',serial:'REAL',package:launch.options.official_packages[0],android_user:androidUser}
            frozen={token:'sm-'+calls.length,issues:{errors:[]},plan:{options:launch.options,targets:[target],entries,
              assignment_count:entries.length,task_count:launch.merge_same_username_tasks?1:entries.length,
              assignments:[{executor_index:0,start:0,end:entries.length}],
              profile_actions:launch.settings.features.follow_users?['follow']:[],
              post_actions:launch.settings.post_settings.enable_repost?['repost']:[]}}
            return frozen
          }
          case 'create_super_marketing': {
            if(args.token!==frozen.token || frozen.plan.targets[0].android_user!==androidUser)throw Error('Update the preview')
            const job={options:args.launch.options,settings:args.launch.settings,entries, data_type:dataset.data_type,
              strategy:dataset.strategy,target:frozen.plan.targets[0],campaign_id:'fixture',tolerant_failures:args.launch.merge_same_username_tasks}
            row={id:7,script:'super_marketing',platform:job.options.platform,status:2,serial:'REAL',retry_count:0,
              package:job.target.package,message:'Confirmed',config:{campaign:job}}
            return {ids:[7],errors:[]}
          }
          case 'list_tasks_paged': return {data:row?[row]:[],total:row?1:0}
          case 'get_task_params': return row?.config
          case 'warmup_queue_options': return {max_retry_count:3}
          case 'retry_task': row={...row,status:0};return null
          case 'resolve_super_marketing_legacy_review': {
            if(row.config.campaign_review!=='open')throw Error('The assignment has already changed')
            const config={...row.config}
            if(args.keep)delete config.campaign_review
            else config.campaign_review='cancelled'
            row={...row,status:args.keep?0:3,config}
            return null
          }
        }
      }}
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    await page.getByRole('button',{name:'Campaigns',exact:true}).click()
    const dialog=page.getByRole('dialog',{name:'Campaigns'})
    const button=name=>dialog.getByRole('button',{name,exact:true})
    const previewButton=button('Preview'), createButton=button('queue up')
    await dialog.getByRole('checkbox',{name:/Фикстура/}).check()
    assert(await createButton.isDisabled())
    await dialog.getByLabel('Title:',{exact:true}).fill('First set')
    await dialog.getByLabel('Goals, one per line').fill('alice\nbad name\nbob\ncarol')
    await dialog.getByLabel('Distribution').selectOption('consume_once')
    await button('Import').click()
    await dialog.getByText('Total 3 · Available 3 · Assigned 0').waitFor()
    await dialog.getByRole('list',{name:'Rejected lines of import'}).getByText('Line 2 - Incorrect profile name - bad name').waitFor()
    assert.match(await dialog.getByLabel('Goals, one per line').inputValue(),/bad name/)
    await dialog.getByRole('checkbox',{name:'Follow',exact:true}).check()
    await previewButton.click()
    await dialog.getByText('Assignments 3 · Task 3').waitFor()
    await dialog.getByRole('checkbox',{name:/Объединять цели/}).check()
    assert(await createButton.isDisabled())
    await previewButton.click()
    await dialog.getByText('Appointments 3 · Task 1').waitFor()
    await page.evaluate(()=>window.androidUser=12)
    await createButton.click()
    await dialog.getByRole('alert').getByText(/Обновите предпросмотр/).waitFor()
    await previewButton.click()
    await dialog.getByRole('option',{name:/@owner.*Android 12/}).waitFor({state:'attached'})
    await createButton.click()
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    assert.equal(await dialog.getByLabel('Goals, one per line').inputValue(),'alice\nbob\ncarol')
    assert.equal(await dialog.getByLabel('Distribution').inputValue(),'consume_once')
    assert(await createButton.isDisabled())
    assert.equal(await dialog.getByRole('checkbox',{name:/Снимок старой задачи неполный/}).count(),0)
    await dialog.getByLabel('Platform').selectOption('threads')
    await dialog.getByLabel('Source').selectOption('post_links')
    assert.equal(await dialog.getByRole('checkbox',{name:'Follow',exact:true}).count(),0)
    await dialog.getByRole('checkbox',{name:'Action with publications'}).check()
    await dialog.getByRole('checkbox',{name:'Repose',exact:true}).check()
    await dialog.getByLabel('Goals, one per line').fill('https://www.threads.com/t/ABC123/')
    await button('Import').click()
    await dialog.getByText('Total 1 · Available 1 · Assigned 0').waitFor()
    await previewButton.click()
    await dialog.getByText('Repose',{exact:true}).last().waitFor()
    await button('Close').click()
    await page.evaluate(()=>window.partialCampaign())
    await page.getByRole('button',{name:'Refresh',exact:true}).click()
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    const acknowledgement=dialog.getByRole('checkbox',{name:/Снимок старой задачи неполный/})
    await acknowledgement.waitFor()
    await button('Import').click()
    await dialog.getByText('Total 3 · Available 3 · Assigned 0').waitFor()
    assert(await previewButton.isDisabled())
    await acknowledgement.check()
    await previewButton.click()
    await dialog.getByRole('region',{name:'Campaign preview'}).waitFor()
    await acknowledgement.uncheck()
    assert(await previewButton.isDisabled())
    assert(await createButton.isDisabled())
    await button('Close').click()
    await page.evaluate(()=>window.holdCampaign())
    await page.getByRole('button',{name:'Refresh',exact:true}).click()
    const check=page.getByRole('button',{name:'Verify result',exact:true})
    assert(await check.isEnabled())
    await check.click()
    await page.waitForFunction(()=>calls.some(call=>call.command==='retry_task'&&call.args.id===7))
    for (const keep of [true,false]) {
      await page.evaluate(()=>window.reviewCampaign())
      await page.getByRole('button',{name:'Refresh',exact:true}).click()
      await page.getByText('Assignment awaits decision',{exact:true}).waitFor()
      assert.equal(await check.count(),0)
      const label=keep?'Save assignment':'Cancel the task'
      await page.getByRole('button',{name:keep?label:label+'…',exact:true}).click()
      const decision=page.getByRole('dialog',{name:label+'?'})
      const confirm=decision.getByRole('button',{name:label,exact:true})
      await page.getByText(`Task 7: The old target has already been worked on. ${keep?'Confirm the production if you want to process this goal again.':'The task will be cancelled.'}`,{exact:true}).waitFor()
      assert.equal(await page.evaluate(()=>calls.filter(call=>call.command==='resolve_super_marketing_legacy_review').length),keep?0:1)
      await confirm.click()
      await page.waitForFunction(value=>calls.some(call=>call.command==='resolve_super_marketing_legacy_review'&&call.args.id===7&&call.args.keep===value),keep)
      await page.getByText('Assignment awaits decision',{exact:true}).waitFor({state:'hidden'})
      if(!keep) assert(await page.getByRole('button',{name:'Retry',exact:true}).isDisabled())
    }
    console.log('Super Marketing Chromium: import, merge, stale preview, complete and partial Duplicate, Threads actions, manual verification and legacy review passed')
  } finally {
    await browser?.close()
    if (outDir) await new Promise((resolve,reject)=>server.httpServer.close(error=>error?reject(error):resolve()))
    else await server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
