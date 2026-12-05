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
      let stored={}
      const row={id:7,platform:'threads',script:'scrape_users',serial:'A',status:2,
        config:{mode:'keyword',search_keyword:'archived phrase',max_scrape_count:5000}}
      window.__TAURI_INTERNALS__={
        transformCallback(){return 0},
        async invoke(cmd,args){
          calls.push({cmd,args})
          switch(cmd){
            case 'devices':return [
              {serial:'fixture-tcp',real_serial:'A',state:'device',model:'Fixture A',usb:true},
              {serial:'B',real_serial:'B',state:'device',model:'Fixture B',usb:true}]
            case 'settings':return {}
            case 'task_counts':return [0,0,0,0]
            case 'list_warmup_scripts':return []
            case 'load_scrape_users_settings':return stored
            case 'save_scrape_users_settings':stored=args.settings;return null
            case 'preview_scrape_now':return {targets:[{serial:'A',term:'fixture moon',user}],issues:{errors:[]}}
            case 'scrape_now':return {ids:[7],errors:['Another target is unavailable']}
            case 'list_tasks_paged':return {data:[row],total:1}
            case 'warmup_task_config':return row.config
            case 'warmup_queue_options':return {max_retry_count:3}
          }
        },
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    const dialog=page.locator('dialog[aria-labelledby="scrape-title"]')
    const show=()=>page.getByRole('button',{name:'Collect users',exact:true}).click()
    const close=()=>dialog.getByRole('button',{name:'Close',exact:true}).click()
    await show()
    await dialog.getByLabel('Gather').waitFor()
    assert.equal(await dialog.getByLabel('Gather').inputValue(),'followers')
    assert.equal(await dialog.getByLabel('Maximum names').inputValue(),'50')
    await dialog.getByLabel(/Имена аккаунтов/).fill('  First \n\n @Second ')
    await dialog.getByRole('checkbox',{name:/Fixture A/}).check()
    await dialog.getByRole('button',{name:'Preview'}).click()
    await dialog.getByText(/Android 10/).waitFor()
    let request=await page.evaluate(()=>calls.find(c=>c.cmd==='preview_scrape_now').args)
    assert.deepEqual(request,{serials:['A'],mode:'followers',targetUsername:'@First\n@Second',searchKeyword:'',
      maxScrapeCount:50,selectedPlatform:'instagram'})
    await dialog.getByLabel('Platform').selectOption('threads')
    await dialog.getByLabel('Gather').selectOption('keyword')
    await dialog.getByLabel('Search query').fill(' fixture moon \n second  ')
    await close()
    await show()
    await dialog.getByLabel('Search query').waitFor()
    assert.equal(await dialog.getByLabel('Search query').inputValue(),' fixture moon \n second  ')
    await dialog.getByLabel('Platform').selectOption('threads')
    await dialog.getByRole('checkbox',{name:/Fixture A/}).check()
    await dialog.getByRole('button',{name:'Unload folder'}).click()
    await dialog.getByRole('button',{name:'Preview'}).click()
    await dialog.getByText(/Android 10/).waitFor()
    await page.evaluate(()=>{window.user='12'})
    await dialog.getByRole('button',{name:'Run'}).click()
    await dialog.getByText('Assignments changed. Review the preview again.').waitFor()
    assert.equal(await page.evaluate(()=>calls.filter(c=>c.cmd==='scrape_now').length),0)
    await dialog.getByRole('button',{name:'Run'}).click()
    await dialog.getByText('Another target is unavailable').waitFor()
    request=await page.evaluate(()=>calls.find(c=>c.cmd==='scrape_now').args)
    assert.equal(request.searchKeyword,' fixture moon \n second  ')
    assert.equal(request.selectedPlatform,'threads')
    assert.deepEqual(request.expected,[{serial:'A',term:'fixture moon',user:'12'}])
    assert.equal(await page.evaluate(()=>calls.filter(c=>c.cmd==='open_scrape_download').length),1)
    await dialog.getByRole('button',{name:'View tasks'}).click()
    await page.getByRole('button',{name:'Download file'}).click()
    assert.equal(await page.evaluate(()=>calls.find(c=>c.cmd==='open_scrape_result').args.id),7)
    await page.getByRole('button',{name:'Duplicate',exact:true}).click()
    await dialog.getByLabel('Search query').waitFor()
    assert.equal(await dialog.getByLabel('Search query').inputValue(),'archived phrase')
    assert.equal(await dialog.getByLabel('Maximum names').inputValue(),'5000')
    assert.equal(await dialog.getByLabel('Platform').inputValue(),'threads')
    console.log('Scrape users UI passed defaults, profile, preview, lost assignment, queue, export and duplicate')
  }finally{
    await browser?.close()
    if(outDir)await new Promise(resolve=>server.httpServer.close(resolve))
    else await server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
