const {chromium}=require('playwright-core')
const assert=require('node:assert/strict')

async function run(){
  const {createServer,preview}=await import('vite')
  const outDir=process.env.MATRIH_TEST_PACKED_DIST
  const server=outDir?await preview({build:{outDir},preview:{port:0},logLevel:'error'}):
    await createServer({server:{port:0},logLevel:'error'})
  if(!outDir)await server.listen()
  let browser
  try{
    browser=await chromium.launch({executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,headless:true})
    const page=await browser.newPage()
    await page.addInitScript(()=>{
      window.calls=[]
      window.user='10'
      const row={id:7,platform:'instagram',script:'match_accounts',serial:'A',status:2,package:'com.fixture.ig',config:{package:'com.fixture.ig'}}
      window.__TAURI_INTERNALS__={
        transformCallback(){return 0},
        async invoke(cmd,args){
          calls.push({cmd,args})
          switch(cmd){
            case 'devices':return [{serial:'tcp',real_serial:'A',state:'device',model:'Fixture A',usb:true}]
            case 'settings':return {}
            case 'task_counts':return [0,0,0,0]
            case 'load_launch_options':return {officialPackagesByPlatform:{instagram:['com.fixture.ig']}}
            case 'list_warmup_scripts':return []
            case 'preview_match_tasks':return {targets:[{serial:'A',package:'com.fixture.ig',user}],issues:{errors:[]}}
            case 'create_match_tasks':return {ids:[7],errors:[]}
            case 'list_tasks_paged':return {data:[row],total:1}
            case 'warmup_task_config':return row.config
            case 'warmup_queue_options':return {max_retry_count:3}
            case 'account_match_review':return {token:'fresh',phase:'ready',payload:{
              target:{serial:'A',package:'com.fixture.ig'},android_user:12,complete:false,
              proposals:[{handle:'existing',action:'bind',previous:{id:11,username:'existing',serial:'old'}},
                {handle:'fresh',action:'import'},{handle:'duplicate',action:'conflict'}]}}
          }
        },
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    const dialog=page.locator('dialog[aria-labelledby="match-title"]')
    await page.getByRole('button',{name:'Match accounts',exact:true}).click()
    await dialog.getByRole('checkbox',{name:/Fixture A/}).check()
    await dialog.getByRole('button',{name:'Preview'}).click()
    await dialog.getByText(/Android 10/).waitFor()
    await page.evaluate(()=>{window.user='12'})
    await dialog.getByRole('button',{name:'Run'}).click()
    await dialog.getByText('Assignments changed. Review the preview again.').waitFor()
    assert.equal(await page.evaluate(()=>calls.filter(c=>c.cmd==='create_match_tasks').length),0)
    await dialog.getByRole('button',{name:'Run'}).click()
    await dialog.getByRole('button',{name:'View tasks'}).click()
    await page.getByRole('button',{name:'Account matching',exact:true}).click()
    await dialog.getByText('@existing',{exact:true}).waitFor()
    assert.equal(await dialog.getByRole('button',{name:'Confirm selected'}).isDisabled(),true)
    await dialog.getByRole('row').filter({hasText:'@existing'}).getByRole('checkbox').check()
    await dialog.getByRole('button',{name:'Confirm selected'}).click()
    await dialog.getByText('Re-reading is expected before saving.').waitFor()
    const requests=await page.evaluate(()=>calls.filter(c=>c.cmd==='confirm_account_match'))
    assert.deepEqual(requests.map(c=>c.args),[{id:7,token:'fresh',selected:['existing']}])
    assert.equal(await dialog.getByRole('row').filter({hasText:'@duplicate'}).getByRole('checkbox').count(),0)
    await dialog.getByRole('button',{name:'Close',exact:true}).click()
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    assert.equal(await dialog.getByLabel('Packages').inputValue(),'com.fixture.ig')
    console.log('Account matching: packaged UI preview, drift, queue review, selection and duplication passed')
  }finally{
    await browser?.close()
    if(outDir)await new Promise(resolve=>server.httpServer.close(resolve))
    else await server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
