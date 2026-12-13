const {test,expect}=require('./launch-fixture.cjs');

test('terminal activation follows a replacement without replay',async({page,companyURL})=>{
  await page.request.post(companyURL+'api/company',{data:{world:'cyberpunk',name:'Trial',template:'startup'}});

  let version='first';
  const versions=[];
  const inputFrames=[];

  await page.route('**/api/orchestrator',route=>{
    route.fulfill({
      json:{
        turns:[],
        models:[{id:'local_model',name:'Local model'}],
        selectedProvider:'local_model',
        endpointChoices:{local_model:{model:'same',version}}
      }
    });
  });

  await page.routeWebSocket('**/api/orchestrator/terminal**',ws=>{
    const activation=new URL(ws.url()).searchParams.get('activation');
    versions.push(activation);
    ws.onMessage(msg=>{
      const frame=JSON.parse(msg.toString());
      if(frame.type==='input') inputFrames.push(frame);
    });
    ws.send(JSON.stringify({type:'ready',write:true,message:false}));
    ws.send(JSON.stringify({type:'data',data:'Terminal-'+activation}));
  });

  await page.goto(companyURL);
  await expect(page.locator('#agent-text')).toBeEnabled();
  await page.click('#terminal-tab');
  await expect.poll(()=>versions).toEqual(['first']);
  await expect(page.locator('.xterm-rows').first()).toContainText('Terminal-first');

  await page.locator('.xterm-helper-textarea').first().focus();
  await page.keyboard.press('x');
  await expect.poll(()=>inputFrames.some(frame=>frame.data==='x')).toBe(true);
  inputFrames.length=0;

  version='second';
  await page.evaluate(()=>document.dispatchEvent(new Event('visibilitychange')));
  await expect.poll(()=>versions).toEqual(['first','second']);
  await expect(page.locator('.xterm-rows').first()).toContainText('Terminal-second');

  expect(inputFrames).toHaveLength(0);
});
