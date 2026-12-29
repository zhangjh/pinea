const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, lastCall, settle } = h;

test.describe('平台差异', () => {
  test('Windows：自绘窗口按钮调用 window_ctl', async ({ page }) => {
    await boot(page);
    const ctrls = page.locator('#win-ctrls');
    await expect(ctrls).toBeVisible();

    await ctrls.locator('[data-win="minimize"]').click();
    expect(await lastCall(page, 'window_ctl')).toEqual({ action: 'minimize' });

    await ctrls.locator('[data-win="toggle_maximize"]').click();
    expect(await lastCall(page, 'window_ctl')).toEqual({ action: 'toggle_maximize' });

    await ctrls.locator('[data-win="close"]').click();
    expect(await lastCall(page, 'window_ctl')).toEqual({ action: 'close' });
  });

  test('Windows：顶栏空白处拖动与双击最大化', async ({ page }) => {
    await boot(page);
    await page.evaluate(() => {
      const tb = document.querySelector('#topbar');
      tb.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0, detail: 1 }));
    });
    await settle(page);
    expect(await lastCall(page, 'window_ctl')).toEqual({ action: 'drag' });

    await page.evaluate(() => {
      const tb = document.querySelector('#topbar');
      tb.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0, detail: 2 }));
    });
    await settle(page);
    expect(await lastCall(page, 'window_ctl')).toEqual({ action: 'toggle_maximize' });
  });

  test('macOS：不渲染窗口按钮，历史快捷键提示为 ⌘ Y', async ({ page }) => {
    await boot(page, makeSnapshot(), { mac: true });
    await expect(page.locator('body')).toHaveClass(/mac/);
    await expect(page.locator('#win-ctrls')).toHaveCount(0);
    await expect(page.locator('.rc-all')).toHaveAttribute('title', /⌘ Y/);
    await expect(page.locator('[data-action="open-ai"]')).toHaveAttribute('title', 'AI 助手');
    await expect(page.locator('[data-action="open-palette"]')).toHaveCount(0);
  });

  test('macOS：⌘ 快捷键走外壳通用路径', async ({ page }) => {
    await boot(page, makeSnapshot(), { mac: true });

    await page.keyboard.press('Meta+k');
    await expect(page.locator('#omni-panel')).toBeVisible();
    await expect(page.locator('#addr')).toBeFocused();
    await expect(page.locator('#addr')).toHaveValue('');
    await page.keyboard.press('Escape');
    await expect(page.locator('#omni-panel')).toHaveCount(0);

    await page.keyboard.press('Meta+b');
    await expect(page.locator('body')).toHaveClass(/collapsed/);
    expect(await lastCall(page, 'set_sidebar')).toEqual({ collapsed: true });

    await page.keyboard.press('Meta+t');
    await expect.poll(async () => page.evaluate(() => window.__mock.callsOf('new_tab').length)).toBe(1);

    await page.keyboard.press('Meta+l');
    await expect(page.locator('#addr')).toBeFocused();
    await expect(page.locator('#addr')).toHaveValue('');
    await expect(page.locator('#omni-panel')).toBeVisible();
  });
});
