const {test,expect}=require('./launch-fixture.cjs');

test('interrupted chat keeps a partial reply', async({page,companyURL})=>{
  await page.request.post(companyURL+'api/company',{data:{name:'QA',world:'cyberpunk',template:'startup'}});

  let messagePosted=false;
  await page.route('**/api/orchestrator',route=>{
    if(route.request().method()==='POST'){messagePosted=true;return route.abort();}
    return route.fulfill({json:{
      models:[{id:'local_model',name:'Local model'}],
      selectedProvider:'local_model',
      turns:[
        {id:'msg_1',provider:'local_model',text:'first',state:'interrupted',reply:'partial result'},
        {id:'msg_2',provider:'local_model',text:'second',state:'interrupted'}
      ]
    }});
  });
  await page.goto(companyURL);
  const win=page.locator('#agent-window');
  await expect(win).toContainText('partial result');
  await expect(win.getByText(/Request interrupted/)).toHaveCount(2);
  expect(messagePosted).toBe(false);
  await page.reload();
  await expect(win).toContainText("partial result");
  await expect(win.getByText(/Request interrupted/)).toHaveCount(2);
  expect(messagePosted).toBe(false);
});
