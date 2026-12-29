const { test, expect } = require('@playwright/test');
const { boot, lastCall } = require('./helpers');

test.describe('停靠开发者工具标题条', () => {
  test('默认隐藏，__pineaDockBar 定位并显示标题与关闭按钮', async ({ page }) => {
    await boot(page);
    const bar = page.locator('#devtools-bar');
    await expect(bar).toBeHidden();

    await page.evaluate(() => window.__pineaDockBar({ left: 288, top: 500, width: 900, height: 28 }));
    await expect(bar).toBeVisible();
    await expect(bar.locator('.devtools-bar-title')).toHaveText('开发者工具');
    await expect(bar.locator('.devtools-bar-close')).toHaveAttribute('title', '关闭开发者工具');
    const box = await bar.boundingBox();
    expect(Math.round(box.x)).toBe(288);
    expect(Math.round(box.y)).toBe(500);
    expect(Math.round(box.width)).toBe(900);
    expect(Math.round(box.height)).toBe(28);

    await page.evaluate(() => window.__pineaDockBar(null));
    await expect(bar).toBeHidden();
  });

  test('点击关闭按钮调用 close_devtools', async ({ page }) => {
    await boot(page);
    await page.evaluate(() => window.__pineaDockBar({ left: 288, top: 500, width: 900, height: 28 }));
    await page.locator('.devtools-bar-close').click();
    expect(await lastCall(page, 'close_devtools')).toEqual({});
  });
});
