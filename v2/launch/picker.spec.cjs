const { test, expect } = require('@playwright/test');

test('the papyrus selection and labels fit both languages', async ({ page }) => {
  await page.goto(new URL('#world',process.env.HORNHOOF_PICKER_URL || 'http://127.0.0.1:18472/').href);
  await page.getByRole('radio', {name: /Ancient Egypt/}).locator('..').click();
  await expect(page.locator('html')).toHaveAttribute('data-world', 'egypt');
  for (const language of ['Русский', 'English']) {
    await page.getByRole('button', {name: language}).click();
    const active = page.getByRole('button', {pressed: true});
    await expect(active).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
    for (const card of await page.locator('.card').all()) {
      const gap = await card.evaluate(el => el.getBoundingClientRect().bottom -
        el.querySelector('.caption').getBoundingClientRect().bottom -
        parseFloat(getComputedStyle(el).borderBottomWidth) - parseFloat(getComputedStyle(el).paddingBottom));
      expect(Math.abs(gap)).toBeLessThan(1);
    }
  }
  const selected = page.locator('.card:has(:checked)');
  await expect(selected).toHaveCSS('border-image-source', /card\.webp/);
  await expect(selected).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  await expect(selected.locator('.caption')).toHaveCSS('border-image-source', 'none');
  const inset = await selected.evaluate(el => el.querySelector('img').getBoundingClientRect().left - el.getBoundingClientRect().left);
  expect(inset).toBeGreaterThan(9);
  await expect(page.locator('.card:has(:checked)')).not.toHaveCSS('border-top-color', 'rgb(26, 90, 143)');
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-world', 'egypt');
});

test('choose and reopen a saved starting scene in either world and language', async ({ page, browser }) => {
  const base = process.env.HORNHOOF_PICKER_URL || 'http://127.0.0.1:18472/';
  for (const [world, scenarios] of Object.entries({cyberpunk:['studio','company'], egypt:['village','city']})) {
    for (const [i,lang] of ['en','ru'].entries()) {
      await page.goto(new URL('#world', base).href);
      await page.locator('label.card').filter({has:page.locator('input[value="' + world + '"]')}).click();
      await page.locator('.languages button[value="' + lang + '"]').click();
      await page.locator('#next').click();
      const goal = world + ' ' + lang + ' launch goal';
      await page.getByRole('textbox').fill(goal);
      await page.locator('#save-goal').click();
      const choices = page.locator('#scenario-grid .card');
      await expect(choices).toHaveCount(2);
      await choices.nth(i).click();
      await expect(choices.nth(i).locator('input')).toBeChecked();
      const title = await choices.nth(i).locator('.name').textContent();
      await page.locator('#scenarios-step button[type=submit]').click();
      await expect(page.getByRole('heading', {level:1})).toHaveText(title);
      await expect(page.locator('#scene-goal')).toHaveText(goal);
      await expect(page.locator('#scene-art')).toHaveAttribute('src', new RegExp('/'+scenarios[i]));
      expect(await page.locator('#scene-art').evaluate(img => img.decode().then(() => img.naturalWidth))).toBeGreaterThan(0);
      await expect(page.locator('html')).toHaveAttribute('data-world',world);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
      if (i===1) {
        const fresh = await browser.newPage();
        try {
          await fresh.goto(base);
          await expect(fresh.locator('#scene-goal')).toHaveText(goal);
          await expect(fresh.locator('html')).toHaveAttribute('data-world',world);
        } finally { await fresh.close(); }
      }
    }
  }
});

test('returning to a scene reads the current project goal', async ({ page, request }) => {
  const base = process.env.HORNHOOF_PICKER_URL || 'http://127.0.0.1:18472/';
  const goal = new URL('api/goal', base).href;
  expect((await request.put(goal, {data:{goal:'First draft'}})).ok()).toBeTruthy();
  expect((await request.put(new URL('api/start',base).href, {data:{world:'egypt',scenario:'city'}})).ok()).toBeTruthy();
  await page.goto(base);
  await expect(page.locator('#scene-goal')).toHaveText('First draft');
  await page.locator('a[href="#scenarios"]').click();
  expect((await request.put(goal, {data:{goal:'Edited from another client'}})).ok()).toBeTruthy();
  await page.locator('#scenarios-step button').click();
  await expect(page.locator('#scene-goal')).toHaveText('Edited from another client');
});
