const { test: base, expect } = require('@playwright/test');
const { execFileSync } = require('node:child_process');
const { COMPANY_TEMPLATE_KEYS } = require('@hornhoof/protocol/catalog');

const docker = (...args) => execFileSync('docker',args,{encoding:'utf8'}).trim();
const test = base.extend({
  companyURL: async ({request},use) => {
    const image = process.env.HORNHOOF_TEST_IMAGE;
    if (!image) throw new Error('Set HORNHOOF_TEST_IMAGE to the release image on a disposable Docker engine.');
    const id = docker('run','-d','--pull=never','--read-only','--cap-drop','ALL','--security-opt','no-new-privileges',
      '--memory','128m','--pids-limit','64','--ulimit','fsize=1073741824:1073741824','-e','HORNHOOF_DISK_BYTES=1073741824',
      '--mount','type=volume,dst=/data','-p','127.0.0.1::8080',image);
    try {
      const url = 'http://' + docker('port',id,'8080/tcp') + '/';
      await expect.poll(async () => (await request.get(url+'api/health').catch(() => null))?.status()).toBe(200);
      await use(url);
    } finally { docker('rm','-fv',id); }
  },
});

async function step(page,n) {
  const bar=page.getByRole('progressbar');
  await expect(bar).toHaveAttribute('aria-valuenow',String(n));
  await expect(bar.locator('.passed')).toHaveCount(n);
  const actions=page.locator('main :is(section,form):visible .actions').first();
  const offset=await actions.evaluate(row=>{
    const box=row.getBoundingClientRect(), buttons=[...row.children].map(el=>el.getBoundingClientRect());
    return Math.abs((buttons[0].left+buttons.at(-1).right-box.left-box.right)/2);
  });
  expect(offset).toBeLessThan(2);
}

for (const world of ['cyberpunk','egypt']) {
  for (const [i,lang] of ['en','ru'].entries()) {
    test(world+' '+lang+' completes four steps and opens the same company again', async ({page,browser,request,companyURL})=>{
      await page.goto(companyURL);
      await page.locator('#languages button[value="'+lang+'"]').click();
      await step(page,1);
      await page.reload();
      await page.locator('#create').click();
      await step(page,2);
      await page.locator('#world-grid label').filter({has:page.locator('input[value="'+world+'"]')}).click();
      await expect(page.locator('html')).toHaveAttribute('data-world',world);
      if (world === 'egypt') {
        const selected = page.locator('#world-grid .card:has(:checked)');
        await expect(selected).toHaveCSS('border-image-source', /card\.webp/);
        await expect(page.locator('#languages button[aria-pressed=true]')).toHaveCSS('background-color','rgba(0, 0, 0, 0)');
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
      const templates=page.locator('#template-grid input');
      expect(await templates.evaluateAll(nodes => nodes.map(n=>n.value))).toEqual(['',...COMPANY_TEMPLATE_KEYS]);
      await expect(page.locator('#types-step input[type=radio]')).toHaveCount(COMPANY_TEMPLATE_KEYS.length+1);
      await expect(templates.first()).toBeChecked();
      const kit = i===0 ? '' : 'startup';
      const cards = page.locator('#template-grid .card');
      const pictures = await cards.locator('img').evaluateAll(imgs=>imgs.map(img=>img.getAttribute('src')));
      expect(new Set(pictures).size).toBe(COMPANY_TEMPLATE_KEYS.length+1);
      const selectedCard = cards.filter({has:page.locator('input[value="'+kit+'"]')});
      await selectedCard.click();
      const title = await selectedCard.locator('.name').innerText();
      const thumb = await selectedCard.locator('img').getAttribute('src');
      await page.locator('#types-step a').click();
      await expect(page.locator('#company-name')).toHaveValue(name);
      await page.locator('#name-step button').click();
      await page.reload();
      await expect(page.locator('#template-grid input:checked')).toHaveValue(kit);
      expect((await (await request.get(companyURL+'api/company')).json()).company).toBeNull();
      await page.locator('#types-step button').click();
      await expect(page.getByRole('heading',{level:1})).toHaveText(name);
      await expect(page.getByRole('progressbar')).toHaveCount(0);
      await expect(page.locator('#scene-type')).toHaveText(title);
      await expect(page.locator('#scene-art')).toHaveAttribute('src',thumb.replace('/small-','/'));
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
        await expect(fresh.locator('#scene-art')).toHaveAttribute('src',thumb.replace('/small-','/').replace(/-ru\.webp$/, '-en.webp'));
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
