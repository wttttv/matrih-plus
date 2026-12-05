const assert=require('node:assert/strict')
const {chromium}=require('playwright-core')

async function run(){
  const {createServer,preview}=await import('vite')
  const outDir=process.env.MATRIH_TEST_PACKED_DIST
  const server=outDir?await preview({build:{outDir},preview:{port:0},logLevel:'error'}):
    await createServer({server:{port:0},logLevel:'error'})
  if(!outDir)await server.listen()
  const browser=await chromium.launch({executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,headless:true})
  try{
    const page=await browser.newPage()
    await page.addInitScript(()=>{
      window.calls=[]
      window.fixtureUser=10
      window.__TAURI_INTERNALS__={
        transformCallback(){return 0},
        async invoke(cmd,args){
          window.calls.push({cmd,args})
          switch(cmd){
            case 'devices':return [
              {serial:'A',real_serial:'A',state:'device',usb:true,model:'First'},
              {serial:'B',real_serial:'B',state:'device',usb:true,model:'Second second'},
              {serial:'Fixture._adb-tls-connect._tcp',real_serial:'pending_auth_Fixture._adb-tls-connect._tcp',state:'device',usb:false,model:'wireless'}]
            case 'settings':return {}
            case 'task_counts':return [0,0,0,0]
            case 'load_launch_options':return {close_app:false,task_interval:[1,2]}
            case 'list_warmup_scripts':return []
            case 'preview_device_diagnostic':{
              const {serials,options}=args
              return {
                targets:serials.filter(s=>s==='A').map(serial=>({target:{serial,transport:serial,transport_id:1,user:'10'},
                  android_user:options.mode==='interactive'?window.fixtureUser:null,options})),
                issues:{errors:serials.includes('B')?['B: off']:[]}
              }
            }
            case 'create_device_diagnostic':return {ids:[31],errors:args.serials.includes('B')?['B: off']:[]}
          }
        }
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    const dialog=page.getByRole('dialog',{name:'Diagnostics of devices'})
    const open=()=>page.getByRole('button',{name:'Diagnostics',exact:true}).click()
    const close=()=>dialog.getByRole('button',{name:'Close',exact:true}).click()
    await open()
    await dialog.getByLabel(/Первый/).check()
    await dialog.getByLabel(/Второй/).check()
    assert.equal(await dialog.getByLabel('Regime').inputValue(),'basic')
    assert.equal(await dialog.getByLabel('Minimum').inputValue(),'1')
    await dialog.getByRole('button',{name:'Run',exact:true}).click()
    await dialog.getByRole('button',{name:'View tasks'}).waitFor()
    let first=await page.evaluate(()=>calls.find(c=>c.cmd==='create_device_diagnostic').args)
    assert.equal(first.options.package,null)
    assert.equal(first.options.close_app,false)
    assert.deepEqual(first.serials,['A','B'])
    assert.equal(first.expected.length,1)
    await close()
    await open()
    await dialog.getByLabel(/Первый/).check()
    await dialog.getByLabel('Regime').selectOption('interactive')
    await dialog.getByLabel('Platform').selectOption('threads')
    await dialog.getByLabel('Application package').fill('fixture.threads')
    await dialog.getByRole('button',{name:'Run',exact:true}).click()
    await dialog.getByText(/fixture.threads · Android 10/).waitFor()
    assert.equal(await page.evaluate(()=>calls.filter(c=>c.cmd==='create_device_diagnostic').length),1)
    await page.evaluate(()=>{window.fixtureUser=12})
    await dialog.getByRole('button',{name:'Run',exact:true}).click()
    await dialog.getByText(/fixture.threads · Android 12/).waitFor()
    assert.equal(await page.evaluate(()=>calls.filter(c=>c.cmd==='create_device_diagnostic').length),1)
    await dialog.getByRole('button',{name:'Run',exact:true}).click()
    await dialog.getByRole('button',{name:'View tasks'}).waitFor()
    const call=await page.evaluate(()=>calls.filter(c=>c.cmd==='create_device_diagnostic').at(-1).args)
    assert.equal(call.expected[0].android_user,12)
    assert.equal(call.options.package,'fixture.threads')
    await close()
    await open()
    await dialog.getByLabel(/Беспроводное/).check()
    await dialog.getByRole('button',{name:'Preview'}).click()
    await page.waitForFunction(()=>calls.filter(c=>c.cmd==='preview_device_diagnostic').at(-1)?.args.serials.includes('Fixture._adb-tls-connect._tcp'))
    console.log('Device diagnostics packaged UI: modes, partial creation and drift passed')
  }finally{
    await browser.close()
    if(outDir)await new Promise(resolve=>server.httpServer.close(resolve))
    else await server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
