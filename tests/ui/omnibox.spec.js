const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, callsOf, lastCall, pushSnapshot } = h;

test.describe('地址栏与建议列表', () => {
  test('点击地址栏打开建议面板并展示打开项与本地标签', async ({ page }) => {
    await boot(page);
    await page.locator('#addr').click();

    await expect(page.locator('#omni-panel')).toBeVisible();
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: true });

    const items = page.locator('#omni-list .list-item');
    await expect(items).toHaveCount(2);
    await expect(items.nth(0).locator('.li-title')).toHaveText('打开 https://example.com/');
    await expect(items.nth(0).locator('.li-ico')).toHaveClass(/go/);
    await expect(items.nth(1).locator('.li-title')).toHaveText('Example Domain');
    await expect(items.nth(1).locator('.badge-state')).toHaveText('活跃');
    await expect(page.locator('#omni-count')).toHaveText('2 项');
  });

  test('输入网址回车调用 navigate 并关闭面板', async ({ page }) => {
    await boot(page);
    await page.locator('#addr').click();
    await page.locator('#addr').fill('example.org/path');

    await expect(page.locator('#omni-list .list-item').first().locator('.li-title')).toHaveText(
      '打开 example.org/path'
    );
    await page.locator('#addr').press('Enter');

    expect(await lastCall(page, 'navigate')).toEqual({ input: 'example.org/path' });
    await expect(page.locator('#omni-panel')).toHaveCount(0);
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });
    // Rust 只在主框架提交后才更新 tab.url；提交前地址栏保持刚输入的内容。
    await expect(page.locator('#addr')).toHaveValue('example.org/path');
  });

  test('加载期间地址栏不会被旧地址覆盖，提交后显示真实 URL', async ({ page }) => {
    await boot(page);
    await page.locator('#addr').click();
    await page.locator('#addr').fill('example.org/new');
    await page.locator('#addr').press('Enter');
    await expect(page.locator('#addr')).toHaveValue('example.org/new');

    // 加载中的状态推送仍带着旧地址（url 尚未提交），不能把地址栏刷回去。
    await pushSnapshot(page, `for (const g of snap.groups) for (const n of g.nodes) if (n.id === snap.active_tab) n.loading = true;`);
    await expect(page.locator('#addr')).toHaveValue('example.org/new');

    // 提交后回到真实地址。
    await pushSnapshot(
      page,
      `for (const g of snap.groups) for (const n of g.nodes) if (n.id === snap.active_tab) { n.url = 'https://example.org/new'; n.loading = false; }`
    );
    await expect(page.locator('#addr')).toHaveValue('https://example.org/new');
  });

  test('输入搜索词按当前搜索引擎展示并回车搜索', async ({ page }) => {
    const s = makeSnapshot();
    s.settings.search_engine = 'google';
    await boot(page, s);
    await page.locator('#addr').click();
    await page.locator('#addr').fill('松针 浏览器');

    const first = page.locator('#omni-list .list-item').first();
    await expect(first.locator('.li-title')).toHaveText('搜索 “松针 浏览器”');
    await expect(first.locator('.li-sub')).toHaveText('使用 Google 搜索');
    await expect(first.locator('.li-ico')).toHaveClass(/search/);

    await page.locator('#addr').press('Enter');
    expect(await lastCall(page, 'navigate')).toEqual({ input: '松针 浏览器' });
  });

  test('输入后立刻回车执行当前输入，不会执行上一次列表项', async ({ page }) => {
    await boot(page);
    await page.locator('#addr').click();
    // The list still holds the current URL's items; the draft guard must make
    // Enter execute the freshly typed text instead of the stale tab row.
    await page.evaluate(() => {
      const addr = document.querySelector('#addr');
      addr.value = 'zzz-no-match';
      addr.dispatchEvent(new Event('input', { bubbles: true }));
      addr.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true, cancelable: true })
      );
    });

    await expect.poll(async () => callsOf(page, 'navigate')).toEqual([
      { cmd: 'navigate', args: { input: 'zzz-no-match' } },
    ]);
    expect(await callsOf(page, 'activate_tab')).toEqual([]);
  });

  test('后端搜索结果展示标签与历史并可打开', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      search: {
        tabs: [
          {
            id: 'n9',
            title: '远端标签',
            url: 'https://remote.example/',
            domain: 'remote.example',
            state: 'cold',
            path: '工作 / 研究',
            accessed_at: 1,
            pinned: false,
            retained: false,
          },
        ],
        history: [{ url: 'https://hist.example/x', title: '历史条目', visited_at: 1 }],
      },
    });
    await page.locator('#addr').click();
    await page.locator('#addr').fill('remote');

    const list = page.locator('#omni-list');
    await expect(list.locator('.list-label')).toHaveText(['建议', '标签', '历史']);
    const tabItem = list.locator('.list-item', { hasText: '远端标签' });
    await expect(tabItem.locator('.badge-state')).toHaveText('冷存');
    await expect(tabItem.locator('.li-sub')).toContainText('工作 / 研究 · https://remote.example/');
    const histItem = list.locator('.list-item', { hasText: '历史条目' });
    await expect(histItem.locator('.li-sub')).toHaveText('https://hist.example/x');

    await tabItem.click();
    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n9' });

    await page.locator('#addr').click();
    await page.locator('#addr').fill('remote');
    await page.locator('#omni-list .list-item', { hasText: '历史条目' }).click();
    expect(await lastCall(page, 'navigate')).toEqual({ input: 'https://hist.example/x' });
  });

  test('方向键选择标签项并回车切换', async ({ page }) => {
    await boot(page);
    await page.locator('#addr').click();
    await expect(page.locator('#omni-list .list-item')).toHaveCount(2);

    await page.locator('#addr').press('ArrowDown');
    await expect(page.locator('#omni-list .list-item.sel .li-title')).toHaveText('Example Domain');
    await page.locator('#addr').press('Enter');

    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n1' });
    await expect(page.locator('#omni-panel')).toHaveCount(0);
  });

  test('Escape 关闭面板并让地址栏失焦', async ({ page }) => {
    await boot(page);
    await page.locator('#addr').click();
    await expect(page.locator('#omni-panel')).toBeVisible();
    await page.locator('#addr').press('Escape');

    await expect(page.locator('#omni-panel')).toHaveCount(0);
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });
    await expect(page.locator('#addr')).not.toBeFocused();
  });

  test('Ctrl+L 聚焦并全选地址栏，直接输入可替换', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+l');

    await expect(page.locator('#addr')).toBeFocused();
    await expect(page.locator('#omni-panel')).toBeVisible();
    const sel = await page.evaluate(() => {
      const a = document.querySelector('#addr');
      return [a.selectionStart, a.selectionEnd, a.value.length];
    });
    expect(sel[0]).toBe(0);
    expect(sel[1]).toBe(sel[2]);

    await page.keyboard.type('https://new.example/');
    await page.keyboard.press('Enter');
    expect(await lastCall(page, 'navigate')).toEqual({ input: 'https://new.example/' });
  });

  test('地址栏打开时透明遮罩不覆盖顶栏（二次点击可定位光标）', async ({ page }) => {
    await boot(page);
    await page.locator('#addr').click();
    await expect(page.locator('#omni-panel')).toBeVisible();

    const geom = await page.evaluate(() => {
      const addr = document.querySelector('#addr');
      const r = addr.getBoundingClientRect();
      const bd = document.querySelector('.overlay-backdrop.omni');
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return {
        backdropTop: bd.getBoundingClientRect().top,
        topbarBottom: document.querySelector('#topbar').getBoundingClientRect().bottom,
        hitId: hit && hit.id,
        rect: { left: r.left, top: r.top, width: r.width, height: r.height },
      };
    });
    expect(geom.backdropTop).toBeGreaterThanOrEqual(geom.topbarBottom - 1);
    expect(geom.hitId).toBe('addr');

    const before = (await callsOf(page, 'set_overlay')).length;
    await page.mouse.click(geom.rect.left + geom.rect.width * 0.25, geom.rect.top + geom.rect.height / 2);
    await page.keyboard.type('X');

    const after = await callsOf(page, 'set_overlay');
    expect(after.slice(before)).toEqual([]);
    await expect(page.locator('#omni-panel')).toBeVisible();
    const value = await page.locator('#addr').inputValue();
    expect(value.length).toBe('https://example.com/'.length + 1);
    expect(value).toContain('X');
    expect(value).not.toBe('https://example.com/X');
  });
});
