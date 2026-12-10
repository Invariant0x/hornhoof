const { test: base, expect } = require('@playwright/test');
const { execFileSync } = require('node:child_process');
const { COMPANY_TEMPLATE_KEYS } = require('@hornhoof/protocol/catalog');

const docker = (...args) => execFileSync('docker',args,{encoding:'utf8'}).trim();
const test = base.extend({
  project: async ({request},use) => {
    const image = process.env.HORNHOOF_TEST_IMAGE;
    const testKeys = JSON.stringify(Object.fromEntries(['codex','kimi','custom_api','local_model','glm'].map(id=>[id,Buffer.alloc(32,42).toString('base64')])));
    if (!image) throw new Error('Set HORNHOOF_TEST_IMAGE to the release image on a disposable Docker engine.');
    const id = docker('run','-d','--pull=never','--read-only','--cap-drop','ALL','--security-opt','no-new-privileges',
      '-e','HORNHOOF_PROFILE_PUBLIC_KEYS='+testKeys,'--memory','128m','--pids-limit','64','--ulimit','fsize=1073741824:1073741824','-e','HORNHOOF_DISK_BYTES=1073741824',
      '--mount','type=volume,dst=/data','-p','127.0.0.1::8080',image);
    try {
      const url = 'http://' + docker('port',id,'8080/tcp') + '/';
      await expect.poll(async () => (await request.get(url+'api/health').catch(() => null))?.status()).toBe(200);
      await use({id,url});
    } finally { docker('rm','-fv',id); }
  },
  companyURL: async ({project},use) => { await use(project.url); },
});

function positionsOf(cards) {
  return cards.evaluateAll(els => els.map(el => {
    const {x,y,width,height} = el.getBoundingClientRect();
    return [x+scrollX,y+scrollY,width,height].map(Math.round);
  }));
}

async function chooseLanguage(page,lang) {
  await page.getByRole('combobox').click();
  await page.locator('#locale-options [lang="'+lang+'"]').click();
}

async function step(page,n) {
  await expect(page.locator('#version-mark')).toHaveText(require('../../package.json').version);
  const bar=page.getByRole('progressbar');
  await expect(bar).toHaveAttribute('aria-valuemax','5');
  await expect(bar).toHaveAttribute('aria-valuenow',String(n));
  await expect(bar.locator('.passed')).toHaveCount(n);
  const actions=n===5 ? page.locator('#plan-entry') : page.locator('main :is(section,form):visible .actions').first();
  const offset=await actions.evaluate(row=>{
    const box=row.getBoundingClientRect(), buttons=[...row.children].filter(el=>!el.hidden).map(el=>el.getBoundingClientRect());
    return Math.abs((buttons[0].left+buttons.at(-1).right-box.left-box.right)/2);
  });
  expect(offset).toBeLessThan(2);
}

for (const world of ['cyberpunk','egypt']) {
  for (const [i,lang] of ['en','ru'].entries()) {
    test(world+' '+lang+' completes five steps and opens the same company again', async ({page,browser,request,companyURL})=>{
      await page.goto(companyURL);
      await expect(page.locator('html')).toHaveAttribute('lang','en');
      await chooseLanguage(page,lang);
      await step(page,1);
      await page.reload();
      await expect(page.locator('html')).toHaveAttribute('lang',lang);
      await page.locator('#create').click();
      await step(page,2);
      await page.locator('#world-grid label').filter({has:page.locator('input[value="'+world+'"]')}).click();
      await expect(page.locator('html')).toHaveAttribute('data-world',world);
      await page.locator('#world-step a[href="#connect"]').click();
      await expect(page.locator('#connect-step')).toBeVisible();
      const [create,signin,invite] = await positionsOf(page.locator('#connect-step a'));
      expect(signin[2]).toBe(invite[2]);
      if (page.viewportSize().width < 360) {
        expect(signin[0]).toBe(invite[0]);
        expect(invite[1]).toBeGreaterThan(signin[1]+signin[3]);
      } else {
        expect(signin[1]).toBe(invite[1]);
        expect(signin[3]).toBe(invite[3]);
      }
      expect(create[0]).toBe(signin[0]);
      expect(Math.abs(create[0]+create[2]-invite[0]-invite[2])).toBeLessThanOrEqual(1);
      expect(signin[1]).toBeGreaterThan(create[1]+create[3]);
      await page.locator('#create').click();
      await expect(page.locator('#world-step')).toBeVisible();
      if (world === 'egypt') {
        const selected = page.locator('#world-grid .card:has(:checked)');
        await expect(selected).toHaveCSS('border-image-source', /card\.webp/);
        await expect(page.locator('#languages')).toHaveCSS('background-color','rgba(0, 0, 0, 0)');
        await expect(selected.locator('.caption')).toHaveCSS('border-image-source','none');
        const inset = await selected.evaluate(card => card.querySelector('img').getBoundingClientRect().left - card.getBoundingClientRect().left);
        expect(inset).toBeGreaterThan(9);
      }
      await page.reload();
      await expect(page.locator('#world-grid input:checked')).toHaveValue(world);
      await page.locator('#next').click();
      await step(page,3);
      const name=world==='egypt'?'Memphis':'North Studio';
      await expect(page.getByRole('heading',{level:1})).toHaveText(['Your company name','Название твоей компании'][i]);
      await expect(page.locator('#company-name')).toHaveAccessibleName(['Your company name','Название твоей компании'][i]);
      await page.locator('#company-name').fill('   ');
      await page.locator('#name-step button').click();
      await expect(page.locator('#company-name')).toBeFocused();
      await page.locator('#company-name').fill(name);
      await page.reload();
      await expect(page.locator('#company-name')).toHaveValue(name);
      await page.locator('#name-step button').click();
      await step(page,4);
      await expect(page.locator('#preview-guide')).toContainText(world==='egypt' ? [/pharaoh/i,/фараон/i][i] : [/orchestrator/i,/оркестратор/i][i]);
      const templates=page.locator('#template-grid input');
      expect(await templates.evaluateAll(nodes => nodes.map(n=>n.value))).toEqual(['',...COMPANY_TEMPLATE_KEYS]);
      await expect(page.locator('#types-step input[type=radio]')).toHaveCount(COMPANY_TEMPLATE_KEYS.length+1);
      await expect(templates.first()).toBeChecked();
      const kit = i===0 ? '' : 'startup';
      const cards = page.locator('#template-grid .template-choice');
      await expect(page.locator('#types-step img:visible')).toHaveCount(1);
      await page.evaluate(() => document.fonts.ready);
      const positions = () => positionsOf(cards);
      const original = await positions();
      let previousArt = await page.locator('#preview-art').getAttribute('src');
      for (const key of [...COMPANY_TEMPLATE_KEYS,kit]) {
        await cards.filter({has:page.locator('input[value="'+key+'"]')}).click();
        expect(await positions()).toEqual(original);
        const selected = cards.filter({has:page.locator('input:checked')});
        const title = await selected.locator('.pick-name').innerText();
        await expect(page.locator('#template-details').getByRole('heading')).toHaveText(title);
        await expect(selected.locator('.pick-state')).toBeVisible();
        const nextArt = await page.locator('#preview-art').getAttribute('src');
        if (key!=='startup' || !previousArt.includes('template-startup')) expect(nextArt).not.toBe(previousArt);
        previousArt = nextArt;
      }
      const title = await page.locator('#template-details').getByRole('heading').innerText();
      const art = await page.locator('#preview-art').getAttribute('src');
      expect(await page.locator('#preview-art').evaluate(img=>img.getBoundingClientRect().width)).toBeGreaterThan(240);
      await page.locator('#types-step button').click();
      await step(page,5);
      await page.locator('#plan-back').click();
      await page.locator('#types-step a').click();
      await expect(page.locator('#company-name')).toHaveValue(name);
      await page.locator('#name-step button').click();
      await page.reload();
      await expect(page.locator('#template-grid input:checked')).toHaveValue(kit);
      expect((await (await request.get(companyURL+'api/company')).json()).company).toBeNull();
      await page.locator('#types-step button').click();
      await step(page,5);
      await page.reload();
      await step(page,5);
      await expect(page.locator('#plan-providers input')).toHaveCount(5);
      const access = page.locator('#connection-choices label');
      await expect(access).toHaveCount(7);
      const initial = await positionsOf(access);
      for (const id of ['custom_api','local_model','antigravity']) {
        await access.filter({has:page.locator('input[value="'+id+'"]')}).click();
        expect(await positionsOf(access)).toEqual(initial);
        if(id==='antigravity') await expect(page.locator('#plan-command')).toContainText(' '+id+' ');
        else await expect(page.locator('#model-setup')).toBeVisible();
      }
      expect(await access.allTextContents()).not.toEqual(expect.arrayContaining([expect.stringMatching(/Selected|Выбрано/i)]));
      await page.locator('#plan-providers label').filter({has:page.locator('input[value="codex"]')}).click();
      await expect(page.locator('#device-start')).toBeVisible();
      await expect(page.locator('#plan-command')).toBeHidden();
      await page.reload();
      await expect(page.locator('#plan-providers input:checked')).toHaveValue('codex');
      await expect(page.locator('#finish')).toBeEnabled();
      await expect(page.locator('#skip-plan')).toBeVisible();
      await page.locator(i===0?'#finish':'#skip-plan').click();
      await expect(page.getByRole('heading',{level:1})).toHaveText(name);
      const stamp=page.locator('body > .version-mark');
      await expect(stamp).toHaveCount(1);
      await expect(stamp).toHaveCSS('position','fixed');
      await expect(stamp).toHaveCSS('pointer-events','none');
      const corner=await stamp.boundingBox(), viewport=page.viewportSize();
      expect(viewport.width-corner.x-corner.width).toBeCloseTo(12,0);
      expect(viewport.height-corner.y-corner.height).toBeCloseTo(4,0);
      await expect(page.getByRole('progressbar')).toHaveCount(0);
      await expect(page.locator('#scene-type')).toHaveText(title);
      await expect(page.locator('#scene-art')).toHaveAttribute('src',art);
      const company=(await (await request.get(companyURL+'api/company')).json()).company;
      expect(company.template || '').toBe(kit);
      expect(company.scenario).toBeUndefined();
      expect(company.buildings.length===0).toBe(kit==='');
      expect(await page.locator('#scene-art').evaluate(img=>img.decode().then(()=>img.naturalWidth))).toBeGreaterThan(0);
      expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBeTruthy();
      const fresh=await browser.newPage();
      try{
        await fresh.goto(companyURL);
        await expect(fresh.getByRole('heading',{level:1})).toHaveText(name);
        await expect(fresh.locator('#scene-art')).toHaveAttribute('src',art.replace(/-ru\.webp$/, '-en.webp'));
        await expect(fresh.locator('html')).toHaveAttribute('data-world',world);
      } finally {await fresh.close();}
    });
  }
}

test('sign-in and invitation open their own company without creating a local one', async ({page,request,companyURL})=>{
  for (const [mode,destination] of [['signin','https://existing.example/'],['invite','https://existing.example/invite/sample-token']]) {
    await page.goto(companyURL);
    await page.locator('a[href="#'+mode+'"]').click();
    await expect(page.getByRole('progressbar')).toHaveCount(0);
    await page.locator('#address').fill(mode==='invite'?'https://existing.example/':'javascript:alert(1)');
    await page.locator('#existing-step button').click();
    await expect(page.locator('#address')).toBeFocused();
    await page.route(destination,route=>route.fulfill({contentType:'text/html',body:'<title>Existing company</title>'}));
    await page.locator('#address').fill(destination);
    await page.locator('#existing-step button').click();
    await expect(page).toHaveURL(destination);
    expect((await (await request.get(companyURL+'api/company')).json()).company).toBeNull();
  }
});

test('skip remains available when the subscription service is unavailable',async({page,companyURL})=>{
  await page.route('**/api/plans',route=>route.fulfill({status:503,body:''}));
  await page.goto(companyURL);
  await page.locator('#create').click();await page.locator('#next').click();
  await page.locator('#company-name').fill('Offline Studio');await page.locator('#name-step button').click();
  await page.locator('#types-step button').click();
  await expect(page.locator('#plan-retry')).toBeVisible();
  await page.locator('#skip-plan').click();
  await expect(page.getByRole('heading',{level:1})).toHaveText('Offline Studio');
});

test('a machine receipt is reflected in an existing company without repeating setup',async({page,request,project})=>{
  await request.post(project.url+'api/company',{data:{name:'Existing studio',world:'cyberpunk',template:'studio'}});
  await page.goto(project.url);await page.locator('#scene-step a[href="#plans"]').click();
  await expect(page.getByRole('progressbar')).toHaveCount(0);
  await page.locator('#plan-providers label:has(input[value="claude"])').click();
  await expect(page.locator('#plan-command')).toBeVisible();
  const {instance}=await (await request.get(project.url+'api/plans')).json();
  const grant=docker('exec',project.id,'/hornhoof','plan-grant','claude',instance);
  const endpoint = project.url+'api/plan-profile/claude', headers = {Authorization:'Bearer '+grant};
  for (const [stage,text] of [['connecting','Connecting'],['failed','did not finish']]) {
    expect((await request.post(endpoint,{headers,data:stage})).status()).toBe(204);
    await expect(page.locator('#plan-status')).toContainText(text);
  }
  const response=await request.put(endpoint,{
    headers:{Authorization:'Bearer '+grant},data:Buffer.concat([Buffer.from([1]),Buffer.alloc(64)])
  });
  expect(response.status()).toBe(204);
  await expect(page.locator('#plan-status')).toContainText('Claude');
  await expect(page.locator('#plan-instructions')).toBeHidden();
  await page.locator('#finish').click();await expect(page.locator('#heading')).toHaveText('Existing studio');
});

test('the device prompt keeps the code and its copy action aligned',async({page,companyURL,request})=>{
  await request.post(companyURL+'api/company',{data:{name:'Nile',world:'egypt'}});
  await page.goto(companyURL);
  await page.locator('#scene-step a').click();
  await chooseLanguage(page,'ru');
  await page.route('**/api/device/codex',route=>{
    const method=route.request().method();
    const data=method==='POST'?{session:'local-test'}:{stage:'waiting',url:'https://auth.openai.com/codex/device',code:'TEST-CODE'};
    return route.fulfill({status:method==='DELETE'?204:200,contentType:'application/json',body:method==='DELETE'?'':JSON.stringify(data)});
  });
  await page.locator('#plan-providers label:has(input[value="codex"])').click();
  await page.locator('#device-start').click();
  await expect(page.locator('#device-code')).toHaveText('TEST-CODE');
  const a=await page.locator('#device-code').boundingBox(), b=await page.locator('#copy-code').boundingBox();
  expect(Math.abs(a.y-b.y)).toBeLessThan(1);
  expect(Math.abs(a.height-b.height)).toBeLessThan(1);
  const footer=await page.locator('#finish').boundingBox();
  expect(footer.y).toBeGreaterThan(b.y+b.height);
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBeTruthy();
  await page.locator('#device-cancel').click();
  await expect(page.locator('#device-code')).toBeHidden();
});

test('a weekly limit keeps the account connected and offers a check without sign-in',async({page,companyURL})=>{
  await page.route('**/api/plans',async route=>{
    const state=await (await route.fetch()).json();
    await route.fulfill({json:{...state,connected:['claude'],limits:{claude:{window:'seven_day',resetsAt:Math.floor(Date.now()/1000)+86400}}}});
  });
  await page.goto(companyURL);await page.locator('#create').click();await page.locator('#next').click();
  await page.locator('#company-name').fill('Nile');await page.locator('#name-step button').click();
  await page.locator('#types-step button').click();
  await expect(page.locator('#plan-status')).toContainText('Claude is connected. The weekly limit');
  await chooseLanguage(page,'ru');
  await expect(page.locator('#plan-status')).toContainText('Claude подключен. Недельный лимит исчерпан. Модель временно недоступна до');
  await page.locator('#plan-providers label:has(input[value="claude"])').click();
  await expect(page.locator('#plan-command')).toContainText(' claude ');
  await expect(page.locator('#plan-command')).not.toContainText('--sign-in-again');
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('lang','ru');
  await expect(page.locator('#plan-status')).toContainText('Недельный лимит исчерпан');
  await expect(page.locator('#skip-plan')).toBeHidden();
  await page.getByRole('button',{name:'Начать игру',exact:true}).click();
  await expect(page.locator('#heading')).toHaveText('Nile');
});

test('language options work with the keyboard and return focus to the trigger',async({page,companyURL})=>{
  await page.goto(companyURL);
  const menu=page.getByRole('combobox'), list=page.getByRole('listbox');
  await menu.click();await page.keyboard.press('Escape');
  await expect(list).toBeHidden();
  await menu.focus();await page.keyboard.press('Enter');
  await expect(list).toBeVisible();
  await page.keyboard.press('End');await page.keyboard.press('Escape');
  await expect(list).toBeHidden();await expect(menu).toBeFocused();
  await expect(page.locator('html')).toHaveAttribute('lang','en');
  await page.keyboard.press('Space');await page.keyboard.press('ArrowDown');await page.keyboard.press('Enter');
  await expect(page.locator('html')).toHaveAttribute('lang','ru');
  await menu.focus();await page.keyboard.press('e');await page.keyboard.press('Enter');
  await expect(page.locator('html')).toHaveAttribute('lang','en');
  await menu.click();await page.locator('.brand').click();await expect(list).toBeHidden();
});

test('only a deliberate world switch animates and reduced motion switches immediately',async({page,companyURL})=>{
  await page.goto(companyURL);await page.locator('#create').click();
  const root=page.locator('html');
  const saw=()=>page.evaluate(()=>window.observedDepartures);
  await page.evaluate(()=>{
    window.observedDepartures=[];
    window.worldDurations=[];
    window.particleFlights=[];
    document.addEventListener('animationstart',event=>{
      if(event.animationName==='world-enter') {
        const animation=document.getAnimations().find(a=>a.animationName==='world-enter');
        if(animation) window.worldDurations.push(animation.effect.getTiming().duration);
        const layer=document.querySelector('canvas.world-particles');
        const flight=layer ? {width:layer.width,height:layer.height,inert:layer.inert,grains:0} : null;
        window.particleFlights.push(flight);
        if(layer) setTimeout(()=>{
          const ratio=layer.width/parseFloat(layer.style.width);
          const {data}=layer.getContext('2d').getImageData(0,0,layer.width,layer.height);
          for(let y=0;y<layer.height;y+=Math.ceil(3*ratio)){
            let run=0;
            for(let x=0;x<layer.width;x++){
              if(data[(y*layer.width+x)*4+3]>60)run++;
              else {if(run>0 && run<=5*ratio)flight.grains++;run=0;}
            }
          }
        },450);
      }
    });
    new MutationObserver(()=>{const from=document.documentElement.dataset.leavingWorld;if(from)window.observedDepartures.push(from)})
      .observe(document.documentElement,{attributes:true,attributeFilter:['data-leaving-world']});
  });
  const choose=id=>page.locator('#world-grid label:has(input[value="'+id+'"])').click();
  await choose('egypt');await expect(root).toHaveAttribute('data-world','egypt');
  if(await page.evaluate(()=>typeof document.startViewTransition==='function')) expect(await saw()).toContain('cyberpunk');
  await expect(root).not.toHaveAttribute('data-leaving-world',/.+/);
  await choose('cyberpunk');await expect(root).toHaveAttribute('data-world','cyberpunk');
  await expect(root).not.toHaveAttribute('data-leaving-world',/.+/);
  if (await page.evaluate(()=>typeof document.startViewTransition==='function')) {
    const durations=await page.evaluate(()=>window.worldDurations);
    expect(durations.slice(0,2)).toEqual([1000,1000]);
    const flights=await page.evaluate(()=>window.particleFlights);
    expect(flights).toHaveLength(2);
    for(const flight of flights) {
      expect(flight?.width).toBeGreaterThan(100);
      expect(flight?.height).toBeGreaterThan(50);
      expect(flight?.inert).toBe(true);
      expect(flight?.grains).toBeGreaterThan(100);
    }
  }
  await page.emulateMedia({reducedMotion:'reduce'});const before=await saw();
  await choose('egypt');await expect(root).toHaveAttribute('data-world','egypt');expect(await saw()).toEqual(before);
  await page.emulateMedia({reducedMotion:'no-preference'});
  await page.locator('#world-grid').evaluate(grid=>{
    for(const id of ['cyberpunk','egypt']) grid.querySelector('input[value="'+id+'"]').click();
  });
  await expect(root).not.toHaveAttribute('data-leaving-world',/.+/);
  await expect(root).toHaveAttribute('data-world','egypt');
  await expect(page.locator('.world-particles')).toHaveCount(0);
  await expect(page.locator('#world-grid input[type="radio"]')).toHaveCount(await page.locator('#world-grid > label').count());
  await page.evaluate(()=>Object.defineProperty(document,'startViewTransition',{value:undefined}));
  const count=(await saw()).length;await choose('cyberpunk');
  await expect(root).toHaveAttribute('data-world','cyberpunk');expect((await saw()).length).toBe(count);
});

test('Start game stays available before and after a confirmed model',async({page,request,project})=>{
  await page.goto(project.url);
  await page.locator('#create').click();await page.locator('#next').click();
  await page.locator('#company-name').fill('Delta');await page.locator('#name-step button').click();
  await page.locator('#types-step button').click();
  const start=page.getByRole('button',{name:'Start game',exact:true});
  const skip=page.getByRole('button',{name:'Skip connection',exact:true});
  await expect(skip).toBeVisible();await expect(start).toBeVisible();await expect(start).toBeEnabled();
  await page.locator('#plan-providers label:has(input[value="claude"])').click();
  await expect(start).toBeEnabled();
  const {instance}=await (await request.get(project.url+'api/plans')).json();
  const grant=docker('exec',project.id,'/hornhoof','plan-grant','claude',instance);
  const res=await request.put(project.url+'api/plan-profile/claude',{headers:{Authorization:'Bearer '+grant},data:Buffer.concat([Buffer.from([1]),Buffer.alloc(64)])});
  expect(res.status()).toBe(204);await expect(start).toBeVisible();await expect(skip).toBeHidden();
  const button=await start.boundingBox(), detail=await page.locator('.connection-detail').boundingBox();
  expect(button.y).toBeGreaterThanOrEqual(detail.y+detail.height);
  const back=await page.locator('#plan-back').boundingBox();
  expect(button.width).toBeGreaterThan(back.width);
  expect(button.x).toBeGreaterThanOrEqual(back.x+back.width);
  expect(Math.abs(back.y-button.y)).toBeLessThan(1);
  await start.click();await expect(page.locator('#heading')).toHaveText('Delta');
  await page.locator('#scene-step a[href="#plans"]').click();
  await expect(page.getByRole('button',{name:'Open company'})).toBeVisible();
  await expect(skip).toBeHidden();
});
