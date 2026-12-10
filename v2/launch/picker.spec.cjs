const { test, expect } = require('@playwright/test');

test('the papyrus selection and labels fit both languages', async ({ page }) => {
  await page.goto(process.env.HORNHOOF_PICKER_URL || 'http://127.0.0.1:18472/');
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

test('save and reopen a goal in the selected world', async ({ page }) => {
  await page.goto(process.env.HORNHOOF_PICKER_URL || 'http://127.0.0.1:18472/');
  for (const world of ['cyberpunk', 'egypt']) {
    await page.locator('label.card').filter({has: page.locator('input[value="' + world + '"]')}).click();
    for (const lang of ['ru', 'en']) {
      await page.locator('.languages button[value="' + lang + '"]').click();
      await page.locator('#next').click();
      const field = page.getByRole('textbox');
      const goal = world + ' ' + lang + ' project goal';
      await field.fill(goal);
      await page.locator('#save-goal').click();
      await expect(page.getByRole('status')).toHaveText(lang === 'en' ? 'Goal saved.' : 'Цель сохранена.');
      await page.reload();
      await expect(field).toHaveValue(goal);
      await expect(page.locator('html')).toHaveAttribute('data-world', world);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
      await page.locator('#back').click();
    }
  }
});
