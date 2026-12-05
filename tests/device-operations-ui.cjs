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
      let commands=[{id:1,name:'Home',args:'shell input keyevent 3'}], next=2
      function scope(serial){return {device:{serial,transport:serial,transport_id:4,user:'10'},android_user:10}}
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
            case 'load_launch_options':return {officialPackagesByPlatform:{instagram:['example.ig']}}
            case 'list_warmup_scripts':return []
            case 'pick_device_apks':return ['/fixture/a.apk','/fixture/b.apk']
            case 'preview_device_apps': {
              const request=args.request
              return {token:'apps-proof',plan:{targets:request.serials.map(scope),package:request.package,platform:request.platform,
                action:request.action,files:request.files.map(path=>({path,name:path.split('/').at(-1),hash:'fixture'}))},issues:{errors:[]}}
            }
            case 'run_device_apps':return args.request.action==='install'?
              {created:{ids:[40,41],errors:[]},results:[]}:
              {created:{ids:[],errors:[]},results:[{serial:'A',status:'ok',message:'Data cleared'},{serial:'B',status:'failed',message:'No package'}]}
            case 'list_device_commands':return commands
            case 'save_device_command':{
              const row={id:args.id||next++,name:args.name,args:args.args}
              commands=[...commands.filter(command=>command.id!==row.id),row]
              return commands
            }
            case 'delete_device_command':commands=commands.filter(command=>command.id!==args.id);return commands
            case 'preview_device_command':return {token:'commands-proof',plan:{command:commands.find(command=>command.id===args.id),targets:args.serials.map(scope)},issues:{errors:[]}}
            case 'run_device_command':return {results:[
              {serial:'A',lines:[{line:1,status:'ok',message:'fixture ok'},{line:2,status:'failed',message:'fixture error'}]},
              {serial:'B',lines:[{line:1,status:'skipped',message:'The connection has changed'}]}
            ],issues:{errors:[]}}
          }
        }
      }
      window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}}
    })
    await page.goto(server.resolvedUrls.local[0])
    const apps=page.getByRole('dialog',{name:'Applications on devices'})
    const quick=page.getByRole('dialog',{name:'Fast device commands'})
    const button=(root,name)=>root.getByRole('button',{name,exact:true})
    await button(page,'Apps').click()
    await apps.getByLabel(/Первый/).check()
    await apps.getByLabel(/Второй/).check()
    await apps.getByLabel('Action').selectOption('clear')
    const confirmClear=button(apps,'Confirm cleanup')
    assert(await confirmClear.isDisabled())
    await button(apps,'Preview').click()
    await apps.getByText(/Android 10 · example.ig/).first().waitFor()
    await apps.getByLabel('Android Package').fill('another.clone')
    assert(await confirmClear.isDisabled())
    await button(apps,'Preview').click()
    await confirmClear.click()
    await apps.getByText(/Данные очищены/).waitFor()
    await apps.getByText(/Нет пакета/).waitFor()
    const appRun=await page.evaluate(()=>calls.find(c=>c.cmd==='run_device_apps').args)
    assert.equal(appRun.expected.package,'another.clone')
    assert.equal(appRun.token,'apps-proof')
    assert.deepEqual(appRun.expected.targets.map(target=>[target.device.serial,target.android_user]),[['A',10],['B',10]])
    await apps.getByLabel('Action').selectOption('install')
    await button(apps,'Select APK').click()
    await apps.getByText('b.apk',{exact:true}).waitFor()
    await button(apps,'Preview').click()
    await button(apps,'Confirm APK installation').click()
    await button(apps,'View tasks').waitFor()
    assert.equal(await page.evaluate(()=>calls.filter(c=>c.cmd==='run_device_apps').at(-1).args.expected.files.length),2)
    await button(apps,'Close').click()
    await button(page,'Apps').click()
    await apps.getByLabel(/Беспроводное/).check()
    await button(apps,'Preview').click()
    await page.waitForFunction(()=>calls.filter(c=>c.cmd==='preview_device_apps').at(-1)?.args.request.serials.includes('Fixture._adb-tls-connect._tcp'))
    await button(apps,'Close').click()
    await button(page,'Quick commands').click()
    await button(quick,'New team').click()
    await quick.getByLabel('Title:').fill('Verification')
    await quick.getByLabel('ADB lines').fill('shell echo "hello world"\nshell getprop ro.build.version.sdk')
    await button(quick,'Save').click()
    await quick.getByLabel(/Первый/).check()
    await quick.getByLabel(/Второй/).check()
    assert(await button(quick,'Execute the team').isDisabled())
    await button(quick,'Preview').click()
    await quick.getByText(/hello world/).waitFor()
    await button(quick,'Execute the team').click()
    await quick.getByText(/fixture ok/).waitFor()
    await quick.getByText(/fixture error/).waitFor()
    await quick.getByText(/Изменилось подключение/).waitFor()
    const commandRun=await page.evaluate(()=>calls.find(c=>c.cmd==='run_device_command').args)
    assert.equal(commandRun.token,'commands-proof')
    assert.deepEqual(commandRun.serials,['A','B'])
    assert.equal(commandRun.expected.command.name,'Verification')
    await button(quick,'Delete').click()
    await button(quick,'Confirm removal').click()
    await page.waitForFunction(()=>calls.some(c=>c.cmd==='delete_device_command'))
    await button(quick,'Close').click()
    await button(page,'Quick commands').click()
    await quick.getByLabel(/Беспроводное/).check()
    await button(quick,'Preview').click()
    await page.waitForFunction(()=>calls.filter(c=>c.cmd==='preview_device_command').at(-1)?.args.serials.includes('Fixture._adb-tls-connect._tcp'))
    console.log('Packaged device applications and quick commands UI passed')
  }finally{
    await browser.close()
    if(outDir)await new Promise(resolve=>server.httpServer.close(resolve))
    else await server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
