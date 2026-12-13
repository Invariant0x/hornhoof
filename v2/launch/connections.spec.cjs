const {test,expect}=require('./launch-fixture.cjs');
test('local model connection flow',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  await page.goto(companyURL+'#plans');
  await page.locator('#company-sheet .head-actions .ghost').click();
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await expect(page.locator('#connection-add')).toBeHidden();
  await page.route('**/api/plans',async route=>{
    const resp=await route.fetch();
    const json=await resp.json();
    json.connected=['local_model'];
    json.ready=['local_model'];
    await route.fulfill({response:resp,json});
  });
  await page.reload();
  await page.locator('#company-sheet .head-actions .ghost').click();
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await page.locator('#connection-add summary').click();
  await page.locator('#connection-name').fill('my-local');
  await page.locator('#new-connection button').click();
  await expect(page.locator('#model-providers input:checked')).toHaveValue(/^local_model[.][0-9a-f]{24}$/);
  const fullId=await page.locator('#model-providers input:checked').getAttribute('value');
  const keyInput=page.locator('#model-setup input[name=key]');
  await expect(keyInput).toHaveJSProperty('required',false);
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await page.locator('#connection-add summary').click();
  await page.locator('#connection-name').fill('my-local');
  const [res]=await Promise.all([page.waitForResponse(r=>r.url().includes('/api/connections')&&r.status()===409),page.locator('#new-connection button').click()]);
  expect(res.status()).toBe(409);
  await expect(page.locator('#connection-result')).not.toBeEmpty();
  await expect(page.locator('#connection-name')).toHaveValue('my-local');
  await page.locator('#model-providers label:has(input[value="custom_api"])').click();
  await expect(keyInput).toHaveJSProperty('required',true);
  await expect(page.locator('#connection-add')).toHaveJSProperty('open',false);
  await page.reload();
  const rows=page.locator('#company-sheet tr.rm').filter({hasText:'my-local'});
  await expect(rows).toHaveCount(0);
  await page.locator('#company-sheet .head-actions .ghost').click();
  await page.locator('#model-providers label:has(input[value="local_model"])').click();
  await expect(page.locator('#model-providers input[value="'+fullId+'"]')).toHaveCount(1);
  await expect(page.locator('#model-providers input:checked')).toHaveValue('local_model');
  const overflow=await page.locator('#company-sheet').evaluate(el=>el.scrollWidth-el.clientWidth);
  expect(overflow).toBeLessThanOrEqual(1);
});

test('Kimi starts once and preserves empty subscription table',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  await page.goto(companyURL+'#plans');
  await expect(page.locator('#company-sheet .empty-row')).toBeVisible();
  let postCount=0;
  await page.route('**/api/device/kimi',route=>{
    if(route.request().method()==='POST'){postCount++;return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({stage:'waiting',url:'https://www.kimi.ai/activate',code:'QA-CODE'})});}
    if(route.request().method()==='GET'){return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({stage:'waiting',url:'https://www.kimi.ai/activate',code:'QA-CODE'})});}
    if(route.request().method()==='DELETE'){return route.fulfill({status:204});}
    route.abort();
  });
  await page.locator('#company-sheet .head-actions .btn:not(.ghost)').click();
  await expect(page.locator('.connect-form input[type=radio]')).toHaveCount(5);
  await page.locator('.connect-form input[value="codex"]').check();
  await page.locator('.connect-form input[value="kimi"]').check();
  await expect(page.locator('.connect-form input:checked')).toHaveCount(1);
  await expect(page.locator('.connect-form input[value="kimi"]')).toBeChecked();
  await expect(page.locator('.connect-form input[value="codex"]')).not.toBeChecked();
  await page.locator('.connect-form button[type=submit]').click();
  await expect(page.locator('#device-code')).toBeVisible();
  await expect(page.locator('#verification-site')).toHaveAttribute('href','https://www.kimi.ai/activate');
  expect(postCount).toBe(1);
  await expect(page.locator('#provider-actions .ghost')).toBeVisible();
});

test('terminal copy action has a complete frame',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  await page.goto(companyURL+'#plans');
  await page.locator('#company-sheet .head-actions .btn:not(.ghost)').click();
  await expect(page.locator('.connect-form input[value="antigravity"]')).toBeVisible();
  await page.locator('.connect-form input[value="antigravity"]').check();
  await page.locator('.connect-form button[type=submit]').click();
  await expect(page.locator('#copy-plan')).toBeVisible();
  await expect(page.locator('#provider-actions .ghost')).toBeVisible();
  const gap=await page.evaluate(()=>{
    const a=document.querySelector('#copy-plan').getBoundingClientRect();
    const b=document.querySelector('#provider-actions .ghost').getBoundingClientRect();
    const gx=Math.max(b.left-a.right,a.left-b.right);
    const gy=Math.max(b.top-a.bottom,a.top-b.bottom);
    return Math.max(gx,gy);
  });
  expect(gap).toBeGreaterThan(0);
  const check=async()=>page.evaluate(()=>{
    const s=getComputedStyle(document.querySelector('#copy-plan'));
    return s.clipPath==='none'||s.borderTopWidth==='0px';
  });
  expect(await check()).toBe(true);
  await page.locator('#copy-plan').hover();
  expect(await check()).toBe(true);
  await page.keyboard.press('Tab');
  await page.locator('#copy-plan').focus();
  expect(await check()).toBe(true);
  const outline=await page.evaluate(()=>getComputedStyle(document.querySelector('#copy-plan')).outlineStyle);
  expect(outline).not.toBe('none');
});

test('Codex waits for a person and returns to the table',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  await page.goto(companyURL+'#plans');
  let saved=false;
  await page.route('**/api/plans',async route=>{
    const resp=await route.fetch();
    const json=await resp.json();
    if(saved){json.connected=['codex'];json.activity={codex:{stage:'saved',at:123}};}
    else{json.connected=[];json.activity={codex:{stage:'connecting'}};}
    await route.fulfill({response:resp,json});
  });
  await page.route('**/api/device/codex',route=>{
    if(route.request().method()==='POST'){return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({session:'fixture'})});}
    if(route.request().method()==='GET'){
      if(saved){return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({stage:'saved'})});}
      return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({stage:'waiting',url:'https://example.com/auth',code:'FAKE-CODE'})});
    }
    route.abort();
  });
  await page.locator('#company-sheet .head-actions .btn:not(.ghost)').click();
  await page.locator('.connect-form input[value="codex"]').check();
  await page.locator('.connect-form button[type=submit]').click();
  await expect(page.locator('#device-code')).toBeVisible();
  await expect(page.locator('#verification-site')).toBeVisible();
  await expect(page.locator('#plan-status')).toBeEmpty();
  await expect(page.locator('.connection-detail .busy:visible')).toHaveCount(0);
  saved=true;
  await expect(page.locator('#device-status')).not.toBeEmpty();
  await expect(page.locator('.connection-editor')).toBeHidden({timeout:8000});
  const rows=page.locator('#company-sheet tr.rm').filter({hasText:'Codex'});
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toContainText('Signed in');
});

test('login terminal link and cancel',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  await page.route('**/api/plans',async route=>{
    const resp=await route.fetch();
    const json=await resp.json();
    json.terminalLogin=['claude','antigravity'];
    await route.fulfill({response:resp,json});
  });
  await page.routeWebSocket('**/api/login-terminal/antigravity',ws=>{
    ws.send(JSON.stringify({type:'ready'}));
    ws.send(JSON.stringify({type:'data',data:'Open https://accounts.google.com/test?demo=1\n'}));
  });
  await page.goto(companyURL+'#plans');
  await page.locator('#company-sheet .head-actions .btn:not(.ghost)').click();
  await page.locator('.connect-form input[value="antigravity"]').check();
  await page.locator('.connect-form button[type=submit]').click();
  await expect(page.locator('#login-terminal-start')).toBeHidden();
  await expect(page.locator('#login-terminal-link')).toHaveAttribute('href',/https:\/\/accounts\.google\.com\/test\?demo=1/);
  const gap=await page.evaluate(()=>{
    const link=document.querySelector('#login-terminal-link').getBoundingClientRect();
    const term=document.querySelector('#login-terminal').getBoundingClientRect();
    return term.top-link.bottom;
  });
  expect(gap).toBeGreaterThanOrEqual(12);
  await expect(page.locator('#plan-instructions')).toBeHidden();
  await expect.poll(()=>page.locator('#company-sheet').evaluate(el=>el.scrollWidth-el.clientWidth)).toBeLessThanOrEqual(1);
  await page.locator('#provider-actions .ghost').click();
  await expect(page.locator('.connection-editor')).toBeHidden();
  await expect(page.locator('#login-terminal-link')).toBeHidden();
  await expect(page.locator('#login-terminal-link')).not.toHaveAttribute('href',/./);
});

test('masked code waits for Enter',async({page,request,companyURL})=>{
  const code='mock-pass-123#xyz';
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  await page.route('**/api/plans',async route=>{
    const resp=await route.fetch();
    const json=await resp.json();
    json.terminalLogin=['claude'];
    await route.fulfill({response:resp,json});
  });
  const wsMsgs=[];
  await page.routeWebSocket('**/api/login-terminal/claude',ws=>{
    ws.onMessage(m=>wsMsgs.push(JSON.parse(m.toString())));
    ws.send(JSON.stringify({type:'ready'}));
    ws.send(JSON.stringify({type:'data',data:'https://claude.ai/oauth/authorize?demo=1\n'}));
  });
  await page.goto(companyURL+'#plans');
  await page.locator('#company-sheet .head-actions .btn:not(.ghost)').click();
  await page.locator('.connect-form input[value="claude"]').check();
  await page.locator('.connect-form button[type=submit]').click();
  await expect(page.locator('#login-terminal-start')).toBeHidden();
  await expect(page.locator('#login-terminal-link')).toHaveAttribute('href',/claude\.ai/);
  const term=page.locator('#login-terminal .xterm textarea');
  await term.focus();
  await page.keyboard.type('x');
  await expect(page.locator('#login-terminal-status')).toContainText('Code entered');
  await page.keyboard.press('Backspace');
  await expect(page.locator('#login-terminal-status')).not.toContainText('Code entered');
  await expect.poll(()=>page.evaluate(()=>!!document.querySelector('#login-terminal .xterm.terminal'))).toBe(true);
  for(let i=0;i<2;i++){
    await term.evaluate((el,c)=>{
      const dt=new DataTransfer();
      dt.setData('text/plain',c);
      const event=new ClipboardEvent('paste',{bubbles:true,cancelable:true});
      Object.defineProperty(event,'clipboardData',{value:dt});
      el.dispatchEvent(event);
    },code);
  }
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('#login-terminal-status')).toContainText('Code entered');
  await expect(page.locator('#login-terminal')).not.toContainText(code);
  await expect.poll(()=>wsMsgs.filter(m=>m.type==='input').length).toBe(0);
  await page.keyboard.press('Enter');
  await page.keyboard.press('Enter');
  await expect.poll(()=>wsMsgs.filter(m=>m.type==='input').length).toBe(1);
  const inputs=wsMsgs.filter(m=>m.type==='input');
  expect(inputs).toHaveLength(1);
  expect(inputs[0].data).toBe(code+'\n');
  await page.locator('#provider-actions .ghost').click();
  await expect(page.locator('#login-terminal')).toBeHidden();
});

test('existing Codex account does not start a second login',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  const basePlans=await (await request.get(companyURL+'api/plans')).json();
  let codexRequestCount=0;
  let plansReadCount=0;
  await page.route('**/api/device/codex',route=>{codexRequestCount++;route.abort();});
  await page.route('**/api/plans',route=>{
    plansReadCount++;
    const json={...basePlans,connected:['codex'],activity:{codex:{stage:'saved',at:123}},browserLogin:true};
    route.fulfill({json});
  });
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm').filter({hasText:'Codex'});
  await expect(rows).toHaveCount(1);
  await page.locator('#company-sheet .head-actions .btn:not(.ghost)').click();
  await page.locator('.connect-form input[value="codex"]').check();
  await page.locator('.connect-form button[type=submit]').click();
  await expect(page.locator('#connection-add')).toBeVisible();
  await expect(page.locator('#device-start')).toBeVisible();
  await expect.poll(()=>plansReadCount).toBeGreaterThanOrEqual(2);
  await page.locator('#provider-actions .ghost').click();
  expect(codexRequestCount).toBe(0);
});
