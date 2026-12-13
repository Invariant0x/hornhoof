const {test,expect}=require('./launch-fixture.cjs');

test('pending login restores and cancels',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  let cancelled=false;
  let deleteCount=0;
  let postCount=0;
  let bearerOk=false;
  await page.addInitScript(()=>{
    sessionStorage.setItem('hornhoof.device-login',JSON.stringify({id:'kimi',session:'mock'}));
  });
  await page.route('**/api/plans',async route=>{
    const resp=await route.fetch();
    const json=await resp.json();
    if(!cancelled){
      json.activity={kimi:{stage:'connecting',at:123}};
      json.connected=[];
    }else{
      json.activity={};
      json.connected=[];
    }
    await route.fulfill({response:resp,json});
  });
  await page.route('**/api/device/kimi',route=>{
    const method=route.request().method();
    if(method==='GET'){
      return route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({stage:'waiting',url:'https://www.kimi.ai/activate',code:'QA-CODE'})});
    }
    if(method==='DELETE'){
      deleteCount++;
      bearerOk=route.request().headers()['authorization']==='Bearer mock';
      cancelled=true;
      return route.fulfill({status:204});
    }
    if(method==='POST'){
      postCount++;
      return route.fulfill({status:405});
    }
    route.abort();
  });
  await page.goto(companyURL+'#plans');
  await page.locator('#company-sheet tr.rm').filter({hasText:'Kimi'}).locator('.rowbtn').click();
  await expect(page.locator('#device-code')).toBeVisible();
  await page.getByRole('tab',{name:'Settings'}).click();
  await page.getByRole('tabpanel').getByRole('button',{name:'Cancel sign-in'}).click();
  await page.getByRole('dialog').getByRole('button',{name:'Cancel',exact:true}).click();
  await expect(page.locator('#company-sheet tr.rm').filter({hasText:'Kimi'})).toHaveCount(1);
  await page.getByRole('tabpanel').getByRole('button',{name:'Cancel sign-in'}).click();
  await page.getByRole('dialog').getByRole('button',{name:'Cancel sign-in',exact:true}).click();
  await expect(page.locator('#company-sheet tr.rm').filter({hasText:'Kimi'})).toHaveCount(0);
  expect(deleteCount).toBe(1);
  expect(postCount).toBe(0);
  expect(bearerOk).toBe(true);
});

test('pending login settles',async({page,request,companyURL})=>{
  await request.post(companyURL+'api/company',{data:{name:'Studio',world:'cyberpunk',template:'startup'}});
  let settled=false;
  await page.route('**/api/plans',async route=>{
    const resp=await route.fetch();
    const json=await resp.json();
    if(!settled){
      json.activity={codex:{stage:'connecting',at:123}};
      json.connected=[];
    }else{
      json.activity={};
      json.connected=['codex','local_model','custom_api'];
      json.ready=['local_model','custom_api'];
    }
    await route.fulfill({response:resp,json});
  });
  await page.route('**/api/team/connections/rates',async route=>{
    await route.fulfill({status:200,contentType:'application/json',body:JSON.stringify({assignments:{},rates:{codex:{windows:{seven_day:{used:.5}}}}})});
  });
  await page.goto(companyURL+'#plans');
  await expect(page.locator('#company-sheet tr.rm').filter({hasText:'Codex'})).toContainText('Connecting');
  settled=true;
  const codexRow=page.locator('#company-sheet tr.rm').filter({hasText:'Codex'});
  await expect(codexRow).toContainText('Online');
  await expect(codexRow).toContainText('50%');
  await expect(codexRow).not.toContainText('∞');
  const lmRow=page.locator('#company-sheet tr.rm').filter({hasText:'Local model'});
  await expect(lmRow).toContainText('∞');
  const caRow=page.locator('#company-sheet tr.rm').filter({hasText:'API key'});
  await expect(caRow).toContainText('∞');
});
