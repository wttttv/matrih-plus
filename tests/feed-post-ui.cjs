const assert = require('node:assert/strict')
const { chromium } = require('playwright-core')

async function check() {
  const { createServer } = await import('vite')
  const server = await createServer({ server: { port: 0 }, logLevel: 'error' })
  let browser
  try {
    await server.listen()
    browser = await chromium.launch({ headless: true, executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE })
    const page = await browser.newPage()
    await page.addInitScript(() => {
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => 1,
        invoke: async (name, args) => {
          if (name === 'devices') return [{serial:'offline-1', real_serial:'offline-1', model:'Test',state:'device'}]
          if (name === 'preview_feed_assignment') {
            const targets=[{serial:args.context.serials[0],package:args.context.packages[0],username:null}]
            return {targets,tasks:args.launch.tasks_per_account}
          }
          if (name === 'list_warmup_tasks') return [{id:7,serial:'offline-1',due:0,state:'failed',script:'post'}]
          if (name === 'warmup_task_config') return { tasks_per_account:7,start_time:'2026-12-03 15:17:40',profile:{captions:'Copy'} }
          if (name === 'save_feed_plan') {
            window.weeklyPlan = {...args.plan, id: 3}
            return 3
          }
          if (name === 'feed_plans') return window.weeklyPlan ? [window.weeklyPlan] : []
          if (name === 'create_feed_assignment') {
            window.submittedFeed=args
            return {ids:[51,52],errors:[]}
          }
          if(name==='missing_rotations')return args.serials
          if(name==='get_rotation')return null
          if(name==='load_launch_options')return {task_interval:[1,2],close_app:true}
          if(name==='material_groups')return [{id:9,name:'Test group'}]
          if(name==='load_post_profile' && args.group===9)return window.groupStored || {platform:'threads',title:'Group post',publish_type:2,min_interval:7,max_interval:9,official_packages:['fixture.custom'],clone_package_prefix:'test.clone.'}
          if(name==='save_post_profile' && args.group===9){window.groupStored=args.changes;return}
          if (name === 'load_post_profile') {
            return JSON.parse(localStorage.getItem('post.fixture') || '{"content_type":"1","caption_format":"legacy","post_ratio":"legacy"}')
          }
          if (name === 'save_post_profile') localStorage.setItem('post.fixture', JSON.stringify(args.changes))
          return []
        },
      }
    })
    await page.goto(server.resolvedUrls.local[0])
    await page.getByRole('button', { name: 'Publish', exact: true }).click()
    assert.equal(await page.getByLabel('Placement').inputValue(),'reel')
    await page.getByLabel('Placement').selectOption('post')
    assert.equal(await page.getByLabel('Staffing').inputValue(), 'default')
    assert.equal(await page.getByLabel('Signature format').inputValue(), 'multiline')
    await page.getByLabel('Number of images').fill('3')
    await page.getByLabel('Staffing').selectOption('portrait')
    await page.getByLabel('Signatures', { exact: true }).fill('Verification')
    await page.getByRole('button', { name: 'Save settings' }).click()
    await page.getByText('Settings saved').waitFor()
    await page.getByRole('button', { name: 'Devices', exact: true }).click()
    await page.getByRole('button', { name: 'Publish', exact: true }).click()
    assert.equal(await page.getByLabel('Number of images').inputValue(), '3')
    assert.equal(await page.getByLabel('Staffing').inputValue(), 'portrait')
    assert.equal(await page.getByLabel('Signatures', { exact: true }).inputValue(), 'Verification')
    await page.getByLabel('Task on the account').fill('2')
    await page.getByRole('button', {name:'Launch preview'}).click()
    await page.getByText('Challenge to creation: 2').waitFor()
    await page.getByLabel('Signatures', {exact:true}).fill('After the preview')
    assert.equal(await page.getByRole('button', {name:'Create the tasks of publication'}).count(), 0)
    await page.getByRole('button', {name:'Launch preview'}).click()
    await page.getByRole('button', {name:'Create the tasks of publication'}).click()
    await page.getByText('Tasks created: 2').waitFor()
    await page.getByLabel('Request a change of IP before the task').check()
    await page.getByRole('button',{name:'Launch preview'}).click()
    await page.getByText('No IP change URL specified').waitFor()
    await page.getByRole('button',{name:'Continue',exact:true}).click()
    await page.getByRole('button',{name:'Create the tasks of publication'}).click()
    await page.waitForFunction(()=>window.submittedFeed?.launch?.rotate_proxy===true)
    await page.getByLabel('Request a change of IP before the task').uncheck()
    const submitted=await page.evaluate(()=>window.submittedFeed)
    assert.deepEqual(submitted.context.serials,['offline-1'])
    assert.equal(submitted.launch.profile.captions,'After the preview')
    assert.equal(submitted.expected[0].package,'com.instagram.android')
    await page.getByText('Weekly calendar of publications', {exact:true}).click()
    await page.getByRole('button', {name:'Add a slot'}).click()
    assert.equal(await page.getByLabel('Signatures', {exact:true}).inputValue(), '')
    await page.getByLabel('Platform', {exact:true}).selectOption('threads')
    await page.getByLabel('Type', {exact:true}).selectOption('2')
    await page.getByLabel('Save the draft').check()
    assert.equal(await page.getByLabel('Source', {exact:true}).isVisible(), false)
    assert.equal(await page.getByLabel('Staffing').isVisible(), false)
    await page.getByLabel('Signatures', {exact:true}).fill('Evening')
    await page.getByLabel('Launch time', {exact:true}).fill('18:00')
    await page.getByRole('button', {name:'Slot 1',exact:true}).click()
    assert.equal(await page.getByLabel('Signatures', {exact:true}).inputValue(), 'After the preview')
    await page.getByRole('button', {name:'Keep the schedule'}).click()
    await page.getByText('Schedule retained').waitFor()
    const plan = await page.evaluate(() => window.weeklyPlan)
    assert.equal(plan.launch.profile.captions, 'After the preview')
    assert.equal(plan.slots[0].launch.profile.captions, 'Evening')
    assert.equal(plan.slots[0].context.platform,'threads')
    assert.deepEqual(plan.slots[0].context.packages,['com.instagram.barcelona'])
    assert.equal(plan.slots[0].launch.profile.content_type,2)
    assert.equal(plan.slots[0].launch.profile.save_draft,true)
    assert.equal(plan.slots[0].launch.profile.placement,'')
    assert.deepEqual(plan.slots[0].times, ['18:00'])
    await page.getByRole('button', {name:'Duplicate'}).click()
    await page.getByText('Task settings are open for copying').waitFor()
    assert.equal(await page.getByLabel('Task on the account').inputValue(), '7')
    assert.equal(await page.locator('input[type=date]').inputValue(), '2026-12-03')
    assert.equal(await page.locator('input[type=time]').inputValue(), '15:17')
    await page.getByLabel('Platform', {exact:true}).selectOption('threads')
    await page.getByLabel('Type', {exact:true}).selectOption('2')
    await page.getByLabel('Signatures', {exact:true}).fill('  ')
    await page.getByRole('button',{name:'Save settings'}).click()
    await page.getByText('Text publication requires a signature').waitFor()
    await page.getByLabel('Signatures', {exact:true}).fill('New draft')
    await page.getByLabel('Save the draft').check()
    await page.getByLabel('Label AI').check()
    await page.getByRole('button',{name:'Save settings'}).click()
    await page.getByText('Settings saved').waitFor()
    await page.getByRole('button', {name:'Devices',exact:true}).click()
    await page.getByRole('button', {name:'Publish',exact:true}).click()
    assert.equal(await page.getByLabel('Type', {exact:true}).inputValue(),'2')
    assert.equal(await page.getByLabel('Save the draft').isChecked(),true)
    assert.equal(await page.getByLabel('Label AI').isChecked(),false)
    await page.getByLabel('Platform', {exact:true}).selectOption('instagram')
    assert.equal(await page.getByLabel('Type', {exact:true}).inputValue(),'0')
    await page.getByLabel('Editable profile').selectOption('9')
    await page.waitForFunction(()=>document.querySelector('.feed-post > form textarea')?.value==='Group post')
    assert.equal(await page.getByLabel('Interval from, min').inputValue(),'7')
    assert.equal(await page.getByLabel('Interval before, min').inputValue(),'9')
    await page.getByLabel('Signatures',{exact:true}).fill('Saved automatically')
    await page.waitForFunction(()=>window.groupStored?.title==='Saved automatically')
    const stored=await page.evaluate(()=>window.groupStored)
    assert.deepEqual(stored.official_packages,['fixture.custom'])
    assert.equal(stored.clone_package_prefix,'test.clone.')
    assert.deepEqual(stored.task_interval,[7,9])
    await page.getByLabel('Close app when the task ends').uncheck()
    await page.waitForFunction(()=>window.groupStored?.close_app===false)
    await page.getByLabel('Editable profile').selectOption({label:'Manually'})
    await page.waitForFunction(()=>document.querySelector('.feed-post > form textarea')?.value!=='Saved automatically')
    assert.equal(await page.getByLabel('Close app when the task ends').isChecked(),true)
    assert.equal(await page.getByLabel('Interval from, min').inputValue(),'1')
    assert.equal(await page.getByLabel('Interval before, min').inputValue(),'2')
  } finally {
    await browser?.close()
    await server.close()
  }
}
check().catch(error => { console.error(error); process.exitCode = 1 })
