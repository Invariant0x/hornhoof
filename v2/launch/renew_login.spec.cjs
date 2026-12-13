const {test,expect}=require('./launch-fixture.cjs');

test('same Claude profile recovers after a failed sign-in',async({page,companyURL})=>{
  let wsCount=0,inputCount=0,renewed=false;
  let mockPlans={connected:['claude'],browserLogin:true,terminalLogin:['claude'],ready:[],activity:{},limits:{claude:{window:'seven_day',resetsAt:1}}};
  await page.route('**/api/plans',async route=>{
    const json=await(await route.fetch()).json();
    Object.assign(json,mockPlans);
    if(renewed){json.activity={claude:{stage:'saved',at:974}};json.limits={};}
    await route.fulfill({json});
  });
  const connHandler=async route=>{
    await route.fulfill({json:{assignments:{},signInRequired:renewed?{}:{claude:true},rates:renewed?{claude:{checkedAt:Date.now(),windows:{seven_day:{used:0.07,resetsAt:Math.floor(Date.now()/1000)+86400}}}}:{}}});
  };
  await page.route('**/api/team/connections',connHandler);
  await page.route('**/api/team/connections/rates',connHandler);
  await page.routeWebSocket('**/api/login-terminal/claude',ws=>{
    wsCount++;
    if(wsCount===1){ws.send(JSON.stringify({type:'failed'}));return;}
    ws.send(JSON.stringify({type:'ready'}));
    ws.send(JSON.stringify({type:'data',data:'Open https://claude.ai/oauth/authorize?example=fake\n'}));
    ws.onMessage(()=>{inputCount++;renewed=true;ws.send(JSON.stringify({type:'saved'}));});
  });
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});
  await page.goto(companyURL+'#plans');
  const rows=page.locator('#company-sheet tr.rm');
  const claudeRow=rows.filter({hasText:'Claude'});
  await expect(claudeRow).toContainText('Sign-in required');
  await claudeRow.locator('.rowbtn').click();
  const panel=page.getByRole('tabpanel');
  const signInBtn=panel.getByRole('button',{name:'Sign in again'});
  await expect(signInBtn).toBeEnabled();
  await signInBtn.click();
  const editor=page.locator('.connection-editor');
  await expect(editor).toBeVisible();
  await editor.locator('#login-terminal-start').click();
  await expect(editor.locator('#login-terminal-start')).toBeVisible();
  await editor.locator('#login-terminal-start').click();
  await expect(editor.locator('#login-terminal-link')).toBeVisible();
  await editor.locator('#login-terminal .xterm textarea').focus();
  await page.keyboard.type('fixture');
  await page.keyboard.press('Enter');
  await expect(editor).toBeHidden();
  await expect(claudeRow).toHaveCount(1);
  await expect(claudeRow.locator('.status.ready')).toContainText('Online');
  await expect(claudeRow.locator('.quota-meter b')).toHaveText('7%');
  await page.reload();
  await expect(claudeRow).toHaveCount(1);
  await expect(claudeRow.locator('.status.ready')).toContainText('Online');
  await expect(claudeRow.locator('.quota-meter b')).toHaveText('7%');
  expect(wsCount).toBe(2);
  expect(inputCount).toBe(1);
});
