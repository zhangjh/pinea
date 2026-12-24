const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall } = h;

test.describe('命令面板', () => {
  test('Ctrl+K 打开命令面板并列出最近标签与命令', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');

    await expect(page.locator('.palette')).toBeVisible();
    await expect(page.locator('#pal-input')).toBeFocused();
    await expect(page.locator('#pal-list .list-label').first()).toHaveText('最近标签');
    await expect(page.locator('#pal-list .list-item', { hasText: 'Example Domain' })).toBeVisible();
    await expect(page.locator('#pal-list .list-item', { hasText: '新建标签页' })).toBeVisible();
    await expect(page.locator('#pal-list .list-item', { hasText: '设置' })).toBeVisible();
    await expect(page.locator('#pal-list .list-item.sel')).toHaveCount(1);
  });

  test('过滤并执行「设置」命令打开设置页', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await page.locator('#pal-input').fill('设置');

    const cmd = page.locator('#pal-list .list-item', { hasText: '字号、搜索引擎、历史与默认浏览器' });
    await expect(cmd).toBeVisible();
    await expect(page.locator('#pal-list .list-item')).toHaveCount(2);
    await cmd.click();

    await expect(page.locator('#settings-sheet')).toBeVisible();
    await expect(page.locator('.palette')).toHaveCount(0);
  });

  test('搜索标签并回车切换', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await page.locator('#pal-input').fill('维基');

    const tab = page.locator('#pal-list .list-item', { hasText: '维基百科' });
    await expect(tab).toBeVisible();
    await expect(tab.locator('.badge-state')).toHaveText('冷存');
    await page.locator('#pal-input').press('ArrowDown');
    await page.locator('#pal-input').press('Enter');

    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n3' });
    await expect(page.locator('.palette')).toHaveCount(0);
    await expect(page.locator('.tab-row.active')).toHaveAttribute('data-id', 'n3');
  });

  test('执行「新建标签页」命令', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await page.locator('#pal-input').fill('新建');
    await expect(page.locator('#pal-list .list-item', { hasText: '回到起始页，开始新的浏览' })).toBeVisible();
    await page.locator('#pal-input').press('ArrowDown');
    await page.locator('#pal-input').press('Enter');

    expect(await lastCall(page, 'new_tab')).toEqual({});
    await expect(page.locator('#startpage')).not.toHaveClass(/hidden/);
    await expect(page.locator('.palette')).toHaveCount(0);
  });

  test('Escape 与点击遮罩关闭面板', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await expect(page.locator('.palette')).toBeVisible();
    await page.locator('#pal-input').press('Escape');
    await expect(page.locator('.palette')).toHaveCount(0);
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });

    await page.locator('[data-action="open-palette"]').click();
    await expect(page.locator('.palette')).toBeVisible();
    await page.locator('.overlay-backdrop').click({ position: { x: 40, y: 400 } });
    await expect(page.locator('.palette')).toHaveCount(0);
  });
});
