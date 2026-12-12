const { test: base, expect } = require('@playwright/test');
const { execFileSync } = require('node:child_process');
const { COMPANY_TEMPLATE_KEYS } = require('@hornhoof/protocol/catalog');

const docker = (...args) => execFileSync('docker',args,{encoding:'utf8'}).trim();
const test = base.extend({
  previewWorld: ['egypt',{option:true}],
  project: async ({request,previewWorld},use) => {
    const image = process.env.HORNHOOF_TEST_IMAGE;
    const testKeys = JSON.stringify(Object.fromEntries(['codex','kimi','custom_api','local_model','glm'].map(id=>[id,Buffer.alloc(32,42).toString('base64')])));
    if (!image) throw new Error('Set HORNHOOF_TEST_IMAGE to the release image on a disposable Docker engine.');
    const id = docker('run','-d','--pull=never','--read-only','--cap-drop','ALL','--security-opt','no-new-privileges',
      '-e','HORNHOOF_PREVIEW_WORLD='+previewWorld,'-e','HORNHOOF_PROFILE_PUBLIC_KEYS='+testKeys,'--memory','128m','--pids-limit','64','--ulimit','fsize=1073741824:1073741824','-e','HORNHOOF_DISK_BYTES=1073741824',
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
  await page.locator('main:not([hidden])').first().waitFor();
  const company=await page.locator('#scene-step').isVisible();
  const back=new URL(page.url()).hash;
  if(company && back!=='#settings'){
    await page.locator('#workspace-account').click();
    await page.locator('#account-menu [href="#settings"]').click();
  }
  await page.locator('#languages').click();
  await page.locator('#locale-options [lang="'+lang+'"]').click();
  if(company && back!=='#settings'){
    await page.locator(back==='#plans'?'#game-sections [href="#plans"]':'#map-home').click();
  }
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
      await expect(page.locator('#workspace')).toBeVisible({timeout:40000});
      await expect(page.locator('#company-title')).toHaveText(name);
      const stamp=page.locator('body > .version-mark');
      await expect(stamp).toHaveCount(1);
      await expect(stamp).toHaveCSS('position','fixed');
      await expect(stamp).toHaveCSS('pointer-events','none');
      const corner=await stamp.boundingBox(), viewport=page.viewportSize();
      expect(viewport.width-corner.x-corner.width).toBeCloseTo(12,0);
      expect(viewport.height-corner.y-corner.height).toBeCloseTo(4,0);
      await expect(page.getByRole('progressbar')).toHaveCount(0);
      await expect(page.locator('#scene-type')).toHaveText(title);
      await expect(page.locator('#workspace')).toBeVisible({timeout:30000});
      const company=(await (await request.get(companyURL+'api/company')).json()).company;
      expect(company.template || '').toBe(kit);
      expect(company.scenario).toBeUndefined();
      expect(company.buildings.length===0).toBe(kit==='');
      await expect(page.locator('.world-viewport > canvas,.world-viewport > svg')).toBeVisible();
      expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBeTruthy();
      const fresh=await browser.newPage();
      try{
        await fresh.goto(companyURL);
        await expect(fresh.locator('#company-title')).toHaveText(name);
        await expect(fresh.locator('#agent-window')).toBeVisible({timeout:90000});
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
    const invalid = mode==='invite'
      ? ['https://existing.example/', 'https://existing.example/invite/a/b', 'https://existing.example/invite/a%2Fb', companyURL+'invite/token']
      : ['javascript:alert(1)', 'https://who@example.test/', companyURL];
    for (const address of invalid) {
      await page.locator('#address').fill(address);
      await page.locator('#existing-step button').click();
      await expect(page.locator('#address')).toBeFocused();
      await expect(page).toHaveURL(companyURL+'#'+mode);
    }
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
  await expect(page.locator('#company-title')).toHaveText('Offline Studio');
});

test('a machine receipt is reflected in an existing company without repeating setup',async({page,request,project})=>{
  await request.post(project.url+'api/company',{data:{name:'Existing studio',world:'cyberpunk',template:'studio'}});
  await page.goto(project.url);await page.locator('#game-sections [data-section="subscriptions"]').click();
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
  await page.locator('#game-sections a').click();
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
  await start.click();await expect(page.locator('#company-title')).toHaveText('Delta');
  await page.locator('#game-sections [data-section="subscriptions"]').click();
  await expect(page.getByRole('button',{name:'Open company'})).toBeVisible();
  await expect(skip).toBeHidden();
});

for (const world of ['cyberpunk', 'egypt']) {
  test('only the loading screen is visible until the ' + world + ' map is ready', async ({page, request, project}) => {
    await request.post(project.url+'api/company', {data:{name:'First light',world}});
    let resume;
    const gate = new Promise(resolve => { resume = resolve; });
    const resources = [];
    page.on('request', req => resources.push(new URL(req.url()).pathname));
    await page.route(world==='egypt'?'**/runtime/world.js':'**/runtime/schematic.js', async route => {
      await gate;
      await route.continue().catch(() => {});
    });
    try {
      await page.goto(project.url, {waitUntil:'domcontentloaded'});
      await expect(page.locator('#world-loading')).toBeVisible({timeout:2500});
      await expect(page.locator('#workspace')).toBeHidden();
      await expect(page.locator('#version-mark')).toBeVisible();
    } finally { resume(); }
    await expect(page.locator('#world-loading')).toBeHidden({timeout:90000});
    await expect(page.locator('#workspace')).toBeVisible();
    expect(resources.some(path => path.startsWith('/worlds/egypt/art/runtime'))).toBe(world === 'egypt');
  });
}

test('a newly registered plain world uses the same entry and keeps the terminal out of the loading screen', async ({page,project})=>{
  await page.route(project.url,async route=>{
    const res=await route.fetch(),template=await res.text();
    const body=template.replace(/(<script type="application\/json" id="catalog">)(.*?)(<\/script>)/s,(_,open,data,end)=>{
      const packs=JSON.parse(data),plain=packs.find(p=>!p.engine);
      return open+JSON.stringify([...packs,{...plain,id:'new-world',name:{en:'New world'}}])+end;
    });
    await route.fulfill({response:res,body});
  });
  await page.request.post(project.url+'api/company',{data:{world:'cyberpunk',name:'Atlas'}});
  await page.route('**/api/company',async route=>{
    const res=await route.fetch(),state=await res.json();state.company.world='new-world';
    await route.fulfill({json:state});
  });
  await page.goto(project.url);
  await expect(page.locator('html')).toHaveAttribute('data-world','new-world');
  await expect(page.locator('#conversation-log')).toContainText('I’m your orchestrator');
  await expect(page.locator('#terminal-tab')).toBeVisible();
  await expect(page.locator('#conversation-log article')).toHaveCount(1);
});

test('a failed world download can retry without recreating the company',async({page,request,project})=>{
  await request.post(project.url+'api/company',{data:{name:'Acacia',world:'cyberpunk'}});
  const path='**/runtime/schematic.js';
  await page.route(path,route=>route.abort());
  await page.goto(project.url);
  await expect(page.locator('#world-retry')).toBeVisible();
  await expect(page.locator('#agent-window')).toBeHidden();
  await page.unroute(path);
  await page.locator('#world-retry').click();
  await expect(page.locator('#agent-window')).toBeVisible();
});

test('the company canvas fills the viewport and the chat opens above it',async({page,request,project})=>{
  await request.post(project.url+'api/company',{data:{world:'cyberpunk',name:'Atlas'}});
  await page.goto(project.url);
  await expect(page.locator('#conversation-log')).toContainText('I’m your orchestrator');
  const map=page.locator('#map-host');
  const full=await page.evaluate(()=>({x:0,y:0,width:innerWidth,height:innerHeight}));
  expect(await map.boundingBox()).toEqual(full);
  await page.locator('.window-close').click();
  expect(await map.boundingBox()).toEqual(full);
  await page.locator('#open-agent').click();
  expect(await map.boundingBox()).toEqual(full);
});

test.describe('public catalogue',()=>{
  test.use({previewWorld:''});
  test('only Cyberpunk can create a new company; game previews cannot change selection',async({page,request,project})=>{
    await page.goto(project.url);await page.locator('#create').click();
    const grid=page.locator('#world-grid');
    await expect(grid.locator('input:enabled')).toHaveCount(1,{timeout:2500});
    await expect(grid.locator('input:disabled')).toHaveCount(5);
    await expect(grid.locator('input:checked')).toHaveValue('cyberpunk');
    await expect(grid.getByText('Coming soon',{exact:true})).toHaveCount(5);
    const preview=await request.post(project.url+'api/company',{data:{world:'egypt',name:'Preview'}});
    expect(preview.ok()).toBe(false);
    expect((await(await request.get(project.url+'api/company')).json()).company).toBeNull();
  });
});

test('Egypt keeps the same canvas and camera while the subscriptions scroll is open',async({page,request,project})=>{
  await request.post(project.url+'api/company',{data:{name:'Thebes',world:'egypt'}});
  await page.goto(project.url);
  const canvas=page.locator('#map-host canvas'),nav=page.locator('#game-sections');
  await expect(page.locator('#agent-window')).toBeVisible({timeout:90000});
  await canvas.evaluate(node=>{window.firstWorldCanvas=node;});
  await page.locator('.zoom .zbtn').nth(1).click();
  const zoom=await page.locator('.zoom .zv').innerText();
  for(let i=0;i<2;i++){
    await nav.locator('a').click();
    await expect(page.locator('#company-sheet')).toBeVisible({timeout:2500});
    await expect(nav).toBeVisible();
    await expect(page.locator('#company-sheet')).toHaveCSS('border-image-source',/drawer\.webp/);
    await expect(nav).toHaveCSS('border-image-source',/drawer\.webp/);
    expect(await canvas.evaluate(node=>node===window.firstWorldCanvas)).toBe(true);
    await page.locator('#map-home').click();
    expect(await page.locator('.zoom .zv').innerText()).toBe(zoom);
    await expect(page.locator('#world-loading')).toBeHidden();
  }
});

test('the legacy section order and account menu are preserved over the map',async({page,request,project})=>{
  await request.post(project.url+'api/company',{data:{world:'cyberpunk',name:'Atlas'}});
  await page.goto(project.url);
  const nav=page.locator('#game-sections');
  await expect(nav.locator('[data-section]')).toHaveCount(5,{timeout:3500});
  expect(await nav.locator('[data-section]').evaluateAll(nodes=>nodes.map(n=>n.dataset.section))).toEqual(['map','tasks','people','subscriptions','machines']);
  await page.locator('#workspace-account').click();
  await expect(page.locator('#account-menu')).toBeVisible();
  await page.locator('#account-menu a[href="#settings"]').click();
  await expect(page.locator('#settings-pane')).toBeVisible();
  await expect(page.locator('#settings-pane #languages')).toBeVisible();
  await page.locator('#map-home').click();
  await expect(page.locator('#settings-pane')).toBeHidden();
});

test('the Egypt navigation unrolls across the top and the empty chat has one centered connection action',async({page,request,project})=>{
  await request.post(project.url+'api/company',{data:{world:'egypt',name:'Nile'}});
  await page.goto(project.url);await expect(page.locator('#agent-window')).toBeVisible({timeout:90000});
  await expect(page.locator('#game-sections')).toHaveCSS('border-image-source',/drawer\.webp/,{timeout:3000});
  await expect(page.locator('.game-brand')).toHaveCSS('border-image-source',/tile\.webp/);
  await expect(page.locator('.zoom')).toHaveCSS('border-image-source',/plaque-frame\.webp/);
  const log=page.locator('#conversation-log'),button=log.getByRole('link',{name:'Connect a model'});
  await expect(button).toBeVisible();const region=await log.boundingBox(),action=await button.boundingBox();
  expect(Math.abs((region.x+region.width/2)-(action.x+action.width/2))).toBeLessThan(12);
});

test('the map and agent window open while the inbox is waiting for its first response', async ({page,request,project})=>{
  await request.post(project.url+'api/company',{data:{name:'Atlas',world:'cyberpunk'}});
  let resume;
  const pending=new Promise(resolve=>{resume=resolve;});
  await page.route('**/api/orchestrator',async route=>{await pending;await route.continue().catch(()=>{});});
  try{
    await page.goto(project.url,{waitUntil:'domcontentloaded'});
    await expect(page.locator('#agent-window')).toBeVisible({timeout:4000});
    await expect(page.locator('#world-loading')).toBeHidden();
    await expect(page.locator('#conversation-log')).toContainText('I’m your orchestrator');
  }finally{resume();}
  await expect(page.locator('.chat-connect a')).toBeVisible();
});

test('the acknowledged turn appears without erasing the next draft',async({page,request,project})=>{
  await request.post(project.url+'api/company',{data:{name:'Atlas',world:'cyberpunk'}});
  const view={models:[{id:'local_model',name:'Local model'}],turns:[]};
  let release;
  const gate=new Promise(resolve=>{release=resolve;});
  await page.route('**/api/orchestrator',async route=>{
    if(route.request().method()==='GET')return route.fulfill({json:view});
    await gate;
    await route.fulfill({json:{...view,turns:[{...route.request().postDataJSON(),state:'done',reply:'Received.'}]}});
  });
  await page.goto(project.url);const text=page.locator('#agent-text');
  await expect(text).toBeEnabled();await text.fill('First draft');
  const sent=page.waitForRequest(r=>r.url().endsWith('/api/orchestrator') && r.method()==='POST');
  await text.press('Enter');await sent;await text.fill('Next draft');release();
  await expect(page.getByRole('log')).toContainText('Received.',{timeout:2500});
  await expect(text).toHaveValue('Next draft');
});

for (const world of ['cyberpunk','egypt']) {
  test(world+' shares the company field design with public access controls',async({page,companyURL})=>{
    await page.goto(companyURL);
    await page.locator('#create').click();
    await page.locator('#world-grid label').filter({has:page.locator('input[value="'+world+'"]')}).click();
    await page.locator('#next').click();
    await expect(page.locator('#name-step')).toBeVisible();
    const share=page.locator('#share-company');
    await share.press('Space');
    await expect(share).toBeChecked();
    const style=async selector=>page.locator(selector).evaluate(el=>{
      const css=getComputedStyle(el);
      return [css.backgroundColor,css.borderTopColor,css.borderImageSource,css.minHeight];
    });
    for (const selector of ['.address-input','#owner-email','#owner-password']) {
      expect(await style(selector)).toEqual(await style('#company-name'));
    }
    expect(await share.evaluate(el=>getComputedStyle(el).appearance)).toBe('none');
    expect(await page.locator('#share-fields').evaluate(el=>el.scrollWidth<=el.clientWidth+1)).toBe(true);
  });
}

for (const [world,language] of [['cyberpunk','en'],['egypt','ru']]) {
  test(world+' uses the shared tracker from goal to accepted result',async({page,request,project})=>{
    await request.post(project.url+'api/company',{headers:{Origin:new URL(project.url).origin},data:{name:'Studio',world,template:'startup'}});
    await page.goto(project.url);await page.locator('#agent-window').waitFor();
    await chooseLanguage(page,language);
    await expect(page.locator('[data-section="tasks"]')).toBeEnabled();
    await page.locator('[data-section="tasks"]').click();
    const tracker=page.locator('#goal-tracker');
    await expect(page.locator('#agent-window')).toHaveCSS('display','none');
    await tracker.locator('[name="title"]').fill('Open a studio');
    await tracker.locator('[name="criterion"]').fill('First booking received');
    await tracker.locator('form button[type="submit"]').click();
    await tracker.locator('[data-action="expand"]').click();
    await tracker.locator('[name="title"]').fill('Publish booking page');
    await tracker.locator('[name="criterion"]').fill('Page accepts bookings');
    await tracker.locator('form button[type="submit"]').click();
    await tracker.getByRole('button',{name:/Publish booking page/}).click();
    await tracker.locator('[data-action="report"]').click();
    await tracker.locator('[name="result"]').fill('A test booking produced receipt 42.');
    await tracker.locator('form button[type="submit"]').click();
    await tracker.locator('[data-action="accept"]').click();
    await expect(tracker.locator('progress')).toHaveAttribute('value','1');
    await page.reload();
    await expect(page.locator('#scene-step[data-state="ready"]')).toBeVisible({timeout:90000});
    await expect(tracker.getByRole('heading',{name:'Open a studio'})).toBeVisible();
    await expect(tracker.locator('progress')).toHaveAttribute('value','1');
    expect(await tracker.evaluate(el=>el.scrollWidth<=el.clientWidth+1)).toBe(true);
  });
}

test('Cyberpunk uses the classic chat chrome for actual messages and actions',async({page,request,project})=>{
  await request.post(project.url+'api/company',{headers:{Origin:new URL(project.url).origin},data:{name:'Review',world:'cyberpunk',template:'startup'}});
  await page.route('**/api/orchestrator',r=>r.fulfill({json:{
    models:[{id:'local_model',name:'Local model'}],turns:[{id:'msg_example',provider:'local_model',text:'Review this change',at:1720000000000,state:'done',reply:'**Checked** the receipt.',replyAt:1720000010000,steps:['tracker_report_goal']}]
  }}));
  await page.goto(project.url);const w=page.locator('#agent-window');await expect(w).toBeVisible();
  const colors=await w.evaluate(el=>[el.querySelector('.window-close'),el.querySelector('.window-minimize'),el.querySelector('.window-full')].map(b=>getComputedStyle(b).color));
  expect(new Set(colors).size).toBe(3);
  await expect(w).toHaveCSS('border-top-width','2px');
  await expect(w.locator('.t-bar > button.bar-word').first()).toBeVisible();
  await expect(w.locator('.t-st')).toContainText('Shift+Enter');
  expect(await w.locator('.chat-in').evaluate(el=>parseFloat(getComputedStyle(el).marginLeft))).toBeGreaterThan(0);
  await expect(w.locator('.chat-body strong').filter({hasText:'Checked'})).toBeVisible();
  await expect(w.locator('.chat-msg time')).toHaveCount(2);
  const steps=w.locator('.chat-steps button');await steps.click();await expect(w.locator('.chat-steps-list')).toContainText('tracker_report_goal');
});

async function shortenDeadlines(page) {
  await page.addInitScript(()=>{
    const timeout=AbortSignal.timeout.bind(AbortSignal);
    AbortSignal.timeout=ms=>timeout(ms===15000?250:ms);
  });
}

test('a stalled company read offers retry without losing the draft',async({page,companyURL})=>{
  await shortenDeadlines(page);
  await page.goto(companyURL);
  await page.locator('#create').click();
  await page.locator('#next').click();
  await page.locator('#company-name').fill('North Studio');
  let reads=0;
  await page.route('**/api/company',route=>{if (++reads>1) return route.continue();});
  await page.reload({waitUntil:'domcontentloaded'});
  await page.locator('#retry').click({timeout:4000});
  await expect(page.locator('#company-name')).toHaveValue('North Studio');
  await expect(page.locator('#retry-row')).toBeHidden();
  expect(reads).toBe(2);
});

test('a lost creation reply allows a manual retry without duplicating the company',async({page,request,companyURL})=>{
  await shortenDeadlines(page);
  await page.goto(companyURL);
  await page.locator('#create').click();
  await page.locator('#next').click();
  await page.locator('#company-name').fill('Retry Studio');
  await page.locator('#name-step button').click();
  await page.locator('#types-step button').click();
  const url=companyURL+'api/company';
  let writes=0;
  await page.route(url,async route=>{
    if (route.request().method()!=='POST' || ++writes>1) return route.continue();
    await route.fetch();
  });
  const finish=page.locator('#finish');
  await finish.click();
  await expect(page.locator('#notice')).toContainText('Could not create');
  await expect(finish).toBeEnabled();
  expect(writes).toBe(1);
  const before=(await (await request.get(url)).json()).company;
  expect(before.name).toBe('Retry Studio');
  await finish.click();
  await expect(page.locator('#scene-step')).toBeVisible();
  expect((await (await request.get(url)).json()).company.id).toBe(before.id);
  expect(writes).toBe(2);
});

test('a stalled login releases the form without resubmitting credentials',async({page,companyURL})=>{
  await shortenDeadlines(page);
  await page.route('**/api/company',route=>route.fulfill({status:401}));
  let attempts=0;
  await page.route('**/auth/login',()=>{attempts++;});
  await page.goto(companyURL);
  await page.locator('#guest-email').fill('member@example.test');
  await page.locator('#guest-password').fill('fixture-password');
  await page.locator('#guest-submit').click();
  await expect(page.locator('#guest-status')).not.toBeEmpty();
  await expect(page.locator('#guest-submit')).toBeEnabled();
  expect(attempts).toBe(1);
});

test('a stale address check cannot approve a different company address',async({page,companyURL})=>{
  await page.goto(companyURL);
  await page.locator('#create').click();
  await page.locator('#next').click();
  await page.locator('#company-name').fill('North Studio');
  await page.locator('#share-company').check();
  const field=page.locator('#share-name');
  await field.fill('original');
  await page.locator('#owner-email').fill('owner@example.test');
  await page.locator('#owner-password').fill('fixture-password');
  const pending=Promise.withResolvers();
  await page.route('**/api/link-name?*',route=>{
    if (route.request().url().endsWith('=original')) pending.resolve(route);
    else return route.fulfill({json:{free:false}});
  });
  const next=page.locator('#name-step button');
  await next.click();
  const route=await pending.promise;
  await field.fill('changed');
  await route.fulfill({json:{free:true}});
  await page.waitForFunction(()=>document.querySelector('#name-step').hidden || !document.querySelector('#name-step button').disabled);
  await expect(field).toHaveValue('changed');
  await next.click({timeout:3000});
  await expect(field).toBeFocused();
  await expect(page.locator('#name-step')).toBeVisible();
});

test('a stalled conversation read releases the UI and retries the read',async({page,request,project})=>{
  await request.post(project.url+'api/company',{headers:{Origin:new URL(project.url).origin},data:{name:'Review',world:'cyberpunk',template:'startup'}});
  await shortenDeadlines(page);
  let reads=0;
  await page.route('**/api/orchestrator',async route=>{
    if(++reads===1)return;
    await route.fulfill({json:{models:[],turns:[],companyGoal:{id:'goal',title:'Connection recovered'}}});
  });
  await page.goto(project.url,{waitUntil:'domcontentloaded'});
  await expect(page.locator('#conversation-log')).toContainText('Connection recovered',{timeout:9000});
  expect(reads).toBeGreaterThan(1);
});

for (const lang of ['en','ru']) {
  test('provider readiness survives navigation and preserves the map in '+lang, async({page,request,companyURL})=>{
    const world='cyberpunk';
    await request.post(companyURL+'api/company',{data:{name:'Studio',world,template:'startup'}});
    const assets=[];
    page.on('request',r=>assets.push(new URL(r.url()).pathname));
    let unlocked=false;
    await page.route('**/api/plans',async route=>{
      const original=await (await route.fetch()).json();
      await route.fulfill({json:{...original,connected:['codex','custom_api','local_model','claude'],
        ready:unlocked?['custom_api','local_model']:['custom_api'],pending:['kimi'],unreadable:['glm'],limits:{claude:{window:'seven_day'}}}});
    });
    await page.goto(companyURL);
    await expect(page.locator('#agent-window')).toBeVisible();
    await chooseLanguage(page,lang);
    const original=await page.locator('#map-host .world-viewport').elementHandle();
    await page.locator('[data-section="subscriptions"]').click();
    const card=id=>page.locator('#connection-choices label:has(input[value="'+id+'"])');
    await expect(card('codex')).toContainText(lang==='en'?'Signed in':'Вход выполнен');
    await expect(card('custom_api')).toContainText(lang==='en'?'Chat ready':'Чат доступен');
    await expect(card('local_model')).toContainText(lang==='en'?'Reopen project':'Открой проект');
    await expect(card('kimi')).toContainText(lang==='en'?'Check needed':'Нужна проверка');
    await expect(card('claude')).toContainText(lang==='en'?'Limit reached':'Лимит исчерпан');
    await expect(card('glm')).toContainText(lang==='en'?'Reconnect':'Подключи заново');
    await card('local_model').click();
    await expect(page.locator('#plan-status')).toContainText(lang==='en'?'project manager':'менеджер проектов');
    expect(await page.locator('#company-sheet').evaluate(el=>el.scrollWidth<=el.clientWidth+1)).toBe(true);
    await page.locator('#map-home').click();
    unlocked=true;
    await page.locator('[data-section="subscriptions"]').click();
    await expect(card('local_model')).toContainText(lang==='en'?'Chat ready':'Чат доступен');
    await page.locator('#map-home').click();
    expect(await original.evaluate(el=>el===document.querySelector('#map-host .world-viewport'))).toBe(true);
    expect(assets.filter(path=>path.includes('/art/runtime/'))).toEqual([]);
  });
}

test('changing the model format keeps custom addresses and follows untouched defaults',async({page,companyURL,request})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk'}});
  await page.goto(companyURL+'#plans');
  const select=page.locator('#model-setup select');
  const address=page.locator('#model-setup input[name=baseUrl]');
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await expect(address).toHaveValue('http://localhost:11434/v1');
  await select.selectOption('anthropic');
  await expect(address).toHaveValue('http://localhost:8080');
  await page.locator('#model-providers label:has(input[value="custom_api"])').click();
  const custom='https://openrouter.ai/api/private';
  await address.fill(custom);
  await select.selectOption('anthropic');
  await expect(address).toHaveValue(custom);
});

test('a stalled model check allows editing without a second automatic request',async({page,companyURL,request})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk'}});
  await page.addInitScript(()=>{
    const timeout=AbortSignal.timeout.bind(AbortSignal);
    AbortSignal.timeout=ms=>timeout(ms>90000?250:ms);
  });
  let writes=0;
  await page.route('**/api/model/local_model',route=>{
    if (++writes>1) return route.fulfill({status:204});
  });
  await page.goto(companyURL+'#plans');
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  const model=page.locator('#model-setup input[name=model]');
  await model.fill('local-fixture');
  await page.locator('#model-setup button').click();
  await expect.poll(()=>writes).toBe(1);
  await expect(model).toBeEnabled();
  await expect(model).toHaveValue('local-fixture');
  await expect(page.locator('#model-result')).not.toHaveClass(/busy/);
  expect(writes).toBe(1);
  await model.fill('corrected-fixture');
  await page.locator('#model-setup button').click();
  await expect(page.locator('#model-result')).toHaveText('Connection saved.');
  expect(writes).toBe(2);
});

test('a stalled device request unlocks Connect and keeps manual retry',async({page,companyURL,request})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk'}});
  await shortenDeadlines(page);
  let starts=0;
  await page.route('**/api/device/codex',route=>{
    if (route.request().method()==='POST') {
      if (++starts===1) return;
      return route.fulfill({json:{session:'fixture'}});
    }
    return route.fulfill({json:{stage:'waiting',url:'https://example.test/device',code:'TEST-CODE'}});
  });
  await page.goto(companyURL+'#plans');
  await page.locator('#plan-providers label:has(input[value="codex"])').click();
  const start=page.locator('#device-start');
  await start.click();
  await expect.poll(()=>starts).toBe(1);
  await expect(start).toBeEnabled();
  await expect(page.locator('#device-status')).not.toBeEmpty();
  expect(starts).toBe(1);
  await start.click();
  await expect(page.locator('#device-code')).toHaveText('TEST-CODE');
  expect(starts).toBe(2);
});
