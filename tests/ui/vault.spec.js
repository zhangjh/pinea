const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { makeSnapshot } = require('./fixtures');
const { boot, lastCall, callsOf, emit } = h;

function entry(over = {}) {
  return {
    id: 've-1',
    domain: 'github.com',
    url: 'https://github.com/login',
    title: 'GitHub',
    username: 'alice',
    password: 'pw-1',
    totp: '',
    notes: '',
    has_totp: false,
    created_at: 1,
    updated_at: 1,
    last_used_at: 0,
    ...over,
  };
}

async function openVaultFromSettings(page) {
  await page.locator('[data-action="open-settings"]').click();
  const card = page.locator('#s-vault-card');
  await card.locator('[data-action="open-vault"]').click();
  await expect(page.locator('#vault-sheet')).toBeVisible();
}

test.describe('密码保险库 · 设置与首次设置', () => {
  test('设置卡片展示状态与自动锁定选项', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-settings"]').click();
    const card = page.locator('#s-vault-card');
    await expect(card.locator('.b-card-title')).toContainText('密码与自动填充');
    await expect(card.locator('.b-set-row').first()).toContainText('密码保险库 · 尚未创建');
    await expect(card.locator('[data-action="open-vault"]')).toHaveText('管理保险库');
    await expect(page.locator('#set-vault-autolock')).toHaveValue('15');

    await page.locator('#set-vault-autolock').selectOption('30');
    await expect
      .poll(async () => callsOf(page, 'vault_set_auto_lock'))
      .toEqual([{ cmd: 'vault_set_auto_lock', args: { minutes: 30 } }]);
    await expect(page.locator('#set-vault-autolock')).toHaveValue('30');
  });

  test('无痕工作区禁用保险库入口', async ({ page }) => {
    await boot(page, h.incognitoSnapshot());
    await page.locator('[data-action="open-settings"]').click();
    const card = page.locator('#s-vault-card');
    await expect(card).toContainText('无痕工作区不提供密码保险库');
    await expect(card.locator('[data-action="open-vault"]')).toHaveCount(0);
  });

  test('首次设置校验主密码并强制确认一次性恢复码', async ({ page }) => {
    await boot(page);
    await openVaultFromSettings(page);
    await expect(page.locator('#vault-sheet .sheet-head .sub')).toHaveText('尚未创建');
    await expect(page.locator('#vault-body')).toContainText('创建密码保险库');

    await page.locator('#vault-setup-pass').fill('short');
    await page.locator('#vault-setup-pass2').fill('short');
    await page.locator('[data-action="vault-setup"]').click();
    await expect(page.locator('#vault-setup-msg')).toHaveText('主密码至少 8 个字符');
    expect(await callsOf(page, 'vault_setup')).toEqual([]);

    await page.locator('#vault-setup-pass').fill('master-pass-1');
    await page.locator('#vault-setup-pass2').fill('master-pass-2');
    await page.locator('[data-action="vault-setup"]').click();
    await expect(page.locator('#vault-setup-msg')).toHaveText('两次输入的主密码不一致');
    expect(await callsOf(page, 'vault_setup')).toEqual([]);

    await page.locator('#vault-setup-pass2').fill('master-pass-1');
    await page.locator('#vault-setup-pass2').press('Enter');
    await expect(page.locator('#vault-recovery-code')).toHaveText('AAAA-BBBB-CCCC-DDDD-EEEE-FFFF-GGGG-HHHH');
    expect(await lastCall(page, 'vault_setup')).toEqual({ password: 'master-pass-1' });

    // 恢复码展示期间不能关闭或离开
    await expect(page.locator('#vault-sheet [data-close-overlay]')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(page.locator('#vault-recovery-code')).toBeVisible();
    await expect(page.locator('.toast-title').last()).toHaveText('请先保存恢复码');

    await page.locator('[data-action="vault-recovery-ack"]').click();
    await expect(page.locator('#vault-search')).toBeVisible();
    await expect(page.locator('#vault-sheet .sheet-head .sub')).toHaveText('已解锁 · 0 条');
    await expect(page.locator('#vault-list')).toContainText('还没有保存的密码');
  });
});

test.describe('密码保险库 · 解锁', () => {
  test('主密码解锁，错误时给出提示并保留解锁界面', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      vault: { initialized: true, unlocked: false, entries: [entry()] },
    });
    await openVaultFromSettings(page);
    await expect(page.locator('#vault-body')).toContainText('解锁密码保险库');
    await expect(page.locator('#vault-sheet .sheet-head .sub')).toHaveText('已锁定');

    await page.locator('#vault-unlock-pass').fill('wrong-pass');
    await page.locator('[data-action="vault-unlock"]').click();
    await expect(page.locator('#vault-auth-msg')).toHaveText('主密码不正确');
    await expect(page.locator('#vault-unlock-pass')).toBeVisible();

    await page.locator('#vault-unlock-pass').fill('master-pass-1');
    await page.locator('#vault-unlock-pass').press('Enter');
    await expect(page.locator('#vault-list')).toContainText('GitHub');
    await expect(page.locator('#vault-sheet .sheet-head .sub')).toHaveText('已解锁 · 1 条');
    expect(await lastCall(page, 'vault_unlock')).toEqual({ password: 'master-pass-1' });
  });

  test('恢复码解锁', async ({ page }) => {
    await boot(page, makeSnapshot(), { vault: { initialized: true, unlocked: false, entries: [] } });
    await openVaultFromSettings(page);
    await page.locator('[data-action="vault-auth-tab"][data-mode="recovery"]').click();
    await page.locator('#vault-unlock-code').fill('aaaa-bbbb-cccc-dddd-eeee-ffff-gggg-hhhh');
    await page.locator('[data-action="vault-unlock-recovery"]').click();
    await expect(page.locator('#vault-search')).toBeVisible();
    expect(await lastCall(page, 'vault_unlock_recovery')).toEqual({
      code: 'aaaa-bbbb-cccc-dddd-eeee-ffff-gggg-hhhh',
    });
  });

  test('已绑定系统钥匙串时可用 Touch ID / 系统密码解锁（macOS）', async ({ page }) => {
    await boot(page, makeSnapshot({ platform: 'macos' }), {
      vault: {
        initialized: true,
        unlocked: false,
        os_unlock: true,
        os_backend: 'keychain',
        platform_os: 'keychain',
        entries: [],
      },
    });
    await openVaultFromSettings(page);
    const btn = page.locator('[data-action="vault-unlock-os"]');
    await expect(btn).toContainText('使用 Touch ID / 系统密码 解锁');
    await btn.click();
    await expect(page.locator('#vault-search')).toBeVisible();
    await expect.poll(async () => (await callsOf(page, 'vault_unlock_os')).length).toBe(1);
  });

  test('Windows 平台显示 Windows Hello 解锁', async ({ page }) => {
    await boot(page, makeSnapshot({ platform: 'windows' }), {
      vault: {
        initialized: true,
        unlocked: false,
        os_unlock: true,
        os_backend: 'dpapi',
        platform_os: 'dpapi',
        entries: [],
      },
    });
    await openVaultFromSettings(page);
    await expect(page.locator('[data-action="vault-unlock-os"]')).toContainText('使用 Windows Hello 解锁');
  });

  test('锁定按钮立即锁定并同步设置卡片', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      vault: { initialized: true, unlocked: true, entries: [entry()] },
    });
    await openVaultFromSettings(page);
    await expect(page.locator('.vault-row')).toHaveCount(1);
    await page.locator('#vault-sheet [data-action="vault-lock"]').click();
    await expect(page.locator('#vault-unlock-pass')).toBeVisible();
    await expect.poll(async () => (await callsOf(page, 'vault_lock')).length).toBe(1);

    await page.keyboard.press('Escape');
    await expect(page.locator('#vault-sheet')).toHaveCount(0);
    await page.locator('[data-action="open-settings"]').click();
    const card = page.locator('#s-vault-card');
    await expect(card).toContainText('密码保险库 · 已锁定');
    await expect(card.locator('[data-action="open-vault"]')).toHaveText('解锁');
  });
});

test.describe('密码保险库 · 条目管理', () => {
  const entries = [
    entry(),
    entry({
      id: 've-2',
      domain: 'mail.example.com',
      url: '',
      title: '',
      username: 'bob@example.com',
      password: 'pw-2',
      totp: 'JBSWY3DPEHPK3PXP',
      notes: '工作邮箱',
      has_totp: true,
    }),
  ];

  test('列表、搜索、新增、编辑与删除', async ({ page }) => {
    await boot(page, makeSnapshot(), { vault: { initialized: true, unlocked: true, entries } });
    await openVaultFromSettings(page);
    await expect(page.locator('.vault-row')).toHaveCount(2);
    await expect(page.locator('#vault-sheet .sheet-head .sub')).toHaveText('已解锁 · 2 条');

    await page.locator('#vault-search').fill('bob');
    await expect(page.locator('.vault-row')).toHaveCount(1);
    await expect(page.locator('.vault-row')).toContainText('mail.example.com');
    await page.locator('#vault-search').fill('');
    await expect(page.locator('.vault-row')).toHaveCount(2);

    // 新增
    await page.locator('[data-action="vault-new"]').click();
    await expect(page.locator('#vault-body')).toContainText('新增条目');
    await page.locator('[data-action="vault-save"]').click();
    await expect(page.locator('.toast-title').last()).toHaveText('请填写站点域名');
    expect(await callsOf(page, 'vault_save_entry')).toEqual([]);

    await page.locator('#vf-domain').fill('https://www.Example.org/login');
    await page.locator('#vf-user').fill('carol');
    await page.locator('#vf-pass').fill('secret-3');
    await page.locator('#vf-totp').fill('JBSWY3DPEHPK3PXP');
    await page.locator('#vf-notes').fill('备注');
    await page.locator('#vf-notes').press('Tab');
    await page.locator('[data-action="vault-save"]').click();
    await expect(page.locator('.vault-row')).toHaveCount(3);
    expect((await lastCall(page, 'vault_save_entry')).entry).toMatchObject({
      id: null,
      domain: 'https://www.Example.org/login',
      username: 'carol',
      password: 'secret-3',
      totp: 'JBSWY3DPEHPK3PXP',
      notes: '备注',
    });
    await expect(page.locator('.vault-list')).toContainText('example.org');
    await expect(page.locator('.vault-row').filter({ hasText: 'example.org' })).toContainText('carol');

    // 编辑
    await page.locator('.vault-row').filter({ hasText: 'github.com' }).locator('[data-action="vault-edit"]').click();
    await expect(page.locator('#vf-domain')).toHaveValue('github.com');
    await expect(page.locator('#vf-user')).toHaveValue('alice');
    await expect(page.locator('#vf-pass')).toHaveValue('pw-1');
    await page.locator('#vf-pass').fill('pw-new');
    await page.locator('[data-action="vault-save"]').click();
    await expect(page.locator('.vault-row')).toHaveCount(3);
    expect((await lastCall(page, 'vault_save_entry')).entry).toMatchObject({
      id: 've-1',
      domain: 'github.com',
      username: 'alice',
      password: 'pw-new',
    });

    // 删除：行内二次确认
    const row = page.locator('.vault-row').filter({ hasText: 'github.com' });
    await row.locator('[data-action="vault-delete"]').click();
    await expect(page.locator('.vault-row.confirming')).toHaveCount(1);
    await page.locator('[data-action="vault-delete-cancel"]').click();
    await expect(page.locator('.vault-row.confirming')).toHaveCount(0);
    expect(await callsOf(page, 'vault_delete_entry')).toEqual([]);

    await row.locator('[data-action="vault-delete"]').click();
    await page.locator('[data-action="vault-delete-confirm"]').click();
    await expect(page.locator('.vault-row')).toHaveCount(2);
    expect(await lastCall(page, 'vault_delete_entry')).toEqual({ id: 've-1' });
    await expect(page.locator('#vault-sheet .sheet-head .sub')).toHaveText('已解锁 · 2 条');
  });

  test('TOTP 条目在列表中显示实时验证码', async ({ page }) => {
    await boot(page, makeSnapshot(), { vault: { initialized: true, unlocked: true, entries } });
    await openVaultFromSettings(page);
    const chip = page.locator('.vault-totp');
    await expect(chip.locator('b')).toHaveText('123456');
    await expect(chip.locator('span')).toHaveText(/^\d+s$/);
    expect(await lastCall(page, 'vault_totp_code')).toEqual({ id: 've-2' });
  });

  test('强密码生成器：长度可调、字符集校验、可应用到条目表单', async ({ page }) => {
    await boot(page, makeSnapshot(), { vault: { initialized: true, unlocked: true, entries: [] } });
    await openVaultFromSettings(page);
    await page.locator('[data-action="vault-new"]').click();
    await page.locator('#vf-domain').fill('example.com');
    await page.locator('[data-action="vault-generate"]').click();

    await expect(page.locator('#vault-gen-value')).not.toHaveValue('');
    const generated = await page.locator('#vault-gen-value').inputValue();
    expect(generated.length).toBe(20);
    expect(await lastCall(page, 'vault_generate_password')).toEqual({
      length: 20,
      upper: true,
      lower: true,
      digits: true,
      symbols: true,
    });
    await page.locator('[data-action="vault-gen-use"]').click();
    await expect(page.locator('#vf-pass')).toHaveValue(generated);
    await expect(page.locator('#vf-pass')).toHaveAttribute('type', 'text');
    await page.locator('[data-action="vault-back"]').first().click();
    await expect(page.locator('#vault-search')).toBeVisible();

    // 从列表进入生成器：调整长度与字符集
    await page.locator('[data-action="vault-view-generator"]').click();
    await page.locator('#vault-gen-length').evaluate((el) => {
      el.value = '32';
      el.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await expect
      .poll(async () => (await callsOf(page, 'vault_generate_password')).at(-1).args.length)
      .toBe(32);
    await expect(page.locator('#vault-gen-len')).toHaveText('32');
    expect((await page.locator('#vault-gen-value').inputValue()).length).toBe(32);

    // 全部取消后不再生成并提示
    const before = (await callsOf(page, 'vault_generate_password')).length;
    await page.evaluate(() => {
      for (const el of document.querySelectorAll('[data-gen-opt]')) {
        el.checked = false;
        el.dispatchEvent(new Event('change', { bubbles: true }));
      }
    });
    await expect(page.locator('.toast-title').last()).toHaveText('至少选择一种字符类型');
    await page.waitForTimeout(250);
    expect((await callsOf(page, 'vault_generate_password')).length).toBe(before);
  });
});

test.describe('密码保险库 · 安全设置与导入导出', () => {
  test('修改主密码、重新生成恢复码与系统免密解锁开关', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      vault: { initialized: true, unlocked: true, entries: [], platform_os: 'keychain', os_backend: '' },
    });
    await openVaultFromSettings(page);
    await page.locator('[data-action="vault-view-security"]').click();
    await expect(page.locator('#vault-body')).toContainText('安全设置');

    // 系统免密解锁
    await page.locator('#vault-body [data-action="vault-os-enable"]').click();
    await expect.poll(async () => (await callsOf(page, 'vault_os_enable')).length).toBe(1);
    await expect(page.locator('#vault-body [data-action="vault-os-disable"]')).toHaveCount(1);
    await expect(page.locator('#vault-body')).toContainText('已开启：macOS 钥匙串');

    // 修改主密码
    await page.locator('#vs-old').fill('wrong');
    await page.locator('#vs-new').fill('new-master-1');
    await page.locator('#vs-new2').fill('new-master-1');
    await page.locator('#vault-body [data-action="vault-change-password"]').click();
    await expect(page.locator('#vs-msg')).toHaveText('当前主密码不正确');
    await page.locator('#vs-old').fill('master-pass-1');
    await page.locator('#vault-body [data-action="vault-change-password"]').click();
    await expect.poll(async () => (await callsOf(page, 'vault_change_password')).length).toBe(2);
    await expect(page.locator('#vs-old')).toHaveValue('');

    // 重新生成恢复码：二次确认后展示一次性新码
    await page.locator('[data-action="vault-regen-recovery"]').click();
    await expect(page.locator('.vault-confirm-row')).toBeVisible();
    expect(await callsOf(page, 'vault_regenerate_recovery')).toEqual([]);
    await page.locator('[data-action="vault-regen-recovery"]').click();
    await expect(page.locator('#vault-recovery-code')).toHaveText('1111-2222-3333-4444-5555-6666-7777-8888');
    await page.locator('[data-action="vault-recovery-ack"]').click();
    await expect(page.locator('#vault-body')).toContainText('安全设置');
    await expect(page.locator('#vault-body')).toContainText('已开启：macOS 钥匙串');

    // 关闭系统免密解锁
    await page.locator('#vault-body [data-action="vault-os-disable"]').click();
    await expect.poll(async () => (await callsOf(page, 'vault_os_disable')).length).toBe(1);
    await expect(page.locator('#vault-body [data-action="vault-os-enable"]')).toHaveCount(1);
  });

  test('平台不支持时安全设置与卡片说明降级方式', async ({ page }) => {
    await boot(page, makeSnapshot({ platform: 'linux' }), {
      vault: { initialized: true, unlocked: true, entries: [], platform_os: '' },
    });
    await page.locator('[data-action="open-settings"]').click();
    const card = page.locator('#s-vault-card');
    await expect(card).toContainText('当前平台不支持系统钥匙串免密解锁，仅使用主密码或恢复码');
    await card.locator('[data-action="open-vault"]').click();
    await page.locator('[data-action="vault-view-security"]').click();
    await expect(page.locator('#vault-body')).toContainText('当前平台不支持系统钥匙串免密解锁');
    await expect(page.locator('#vault-body [data-action="vault-os-enable"]')).toHaveCount(0);
  });

  test('导出加密备份：口令校验与成功后展示路径', async ({ page }) => {
    await boot(page, makeSnapshot(), { vault: { initialized: true, unlocked: true, entries: [entry()] } });
    await openVaultFromSettings(page);
    await page.locator('[data-action="vault-view-transfer"]').click();

    await page.locator('#vault-export-pass').fill('short');
    await page.locator('#vault-export-pass2').fill('short');
    await page.locator('[data-action="vault-export"]').click();
    await expect(page.locator('#vault-export-msg')).toHaveText('备份口令至少 8 个字符');
    expect(await callsOf(page, 'vault_export')).toEqual([]);

    await page.locator('#vault-export-pass').fill('export-pass-1');
    await page.locator('#vault-export-pass2').fill('export-pass-2');
    await page.locator('[data-action="vault-export"]').click();
    await expect(page.locator('#vault-export-msg')).toHaveText('两次输入的备份口令不一致');
    expect(await callsOf(page, 'vault_export')).toEqual([]);

    await page.locator('#vault-export-pass2').fill('export-pass-1');
    await page.locator('[data-action="vault-export"]').click();
    await expect(page.locator('.vault-export-done')).toContainText('pinea-vault-export-20261226-120000.json');
    expect(await lastCall(page, 'vault_export')).toEqual({ passphrase: 'export-pass-1' });
  });

  test('导入 CSV 与加密备份：加密备份要求备份口令并展示结果', async ({ page }) => {
    await boot(page, makeSnapshot(), { vault: { initialized: true, unlocked: true, entries: [] } });
    await openVaultFromSettings(page);
    await page.locator('[data-action="vault-view-transfer"]').click();

    const csv = 'name,url,username,password\nGitHub,https://github.com,alice,pw\n';
    await page.locator('#vault-import-file').setInputFiles({
      name: 'passwords.csv',
      mimeType: 'text/csv',
      buffer: Buffer.from(csv),
    });
    await expect(page.locator('.vault-file-name')).toHaveText('passwords.csv');
    await expect(page.locator('#vault-import-pass')).toHaveCount(0);
    await page.locator('[data-action="vault-import-start"]').click();
    await expect(page.locator('.vault-import-result')).toContainText('来源：Chrome CSV；新增 2 条，更新 1 条');
    expect(await lastCall(page, 'vault_import')).toEqual({ content: csv });

    const backup = JSON.stringify({ format: 'pinea-vault-export', version: 1, kdf: {}, blob: 'x' });
    await page.locator('#vault-import-file').setInputFiles({
      name: 'backup.json',
      mimeType: 'application/json',
      buffer: Buffer.from(backup),
    });
    await expect(page.locator('#vault-import-pass')).toBeVisible();
    await page.locator('[data-action="vault-import-start"]').click();
    await expect(page.locator('#vault-import-msg')).toHaveText('请输入备份口令');
    expect((await callsOf(page, 'vault_import')).length).toBe(1);

    await page.locator('#vault-import-pass').fill('backup-pass-1');
    await page.locator('#vault-import-pass').press('Enter');
    await expect.poll(async () => (await callsOf(page, 'vault_import')).length).toBe(2);
    expect(await lastCall(page, 'vault_import')).toEqual({ content: backup, passphrase: 'backup-pass-1' });
    await expect(page.locator('.vault-import-result')).toContainText('新增 2 条，更新 1 条');
  });
});

test.describe('密码保险库 · 自动填充与保存提示', () => {
  test('调用解锁请求（带 saveToken）：解锁后自动完成保存', async ({ page }) => {
    await boot(page, makeSnapshot(), { vault: { initialized: true, unlocked: false, entries: [entry()] } });
    await emit(page, 'vault-unlock-request', { host: 'github.com', saveToken: 'vs_9' });
    await expect(page.locator('#vault-sheet')).toBeVisible();
    await expect(page.locator('#vault-unlock-pass')).toBeVisible();
    await page.locator('#vault-unlock-pass').fill('master-pass-1');
    await page.locator('[data-action="vault-unlock"]').click();
    await expect(page.locator('#vault-sheet')).toHaveCount(0);
    await expect.poll(async () => (await callsOf(page, 'vault_save_prompt_answer')).length).toBe(1);
    expect(await lastCall(page, 'vault_save_prompt_answer')).toEqual({ token: 'vs_9', action: 'save' });
  });

  test('页面下拉请求解锁后：解锁成功自动填充当前页面', async ({ page }) => {
    await boot(page, makeSnapshot(), { vault: { initialized: true, unlocked: false, entries: [entry()] } });
    await emit(page, 'vault-unlock-request', { host: 'github.com' });
    await expect(page.locator('#vault-sheet')).toBeVisible();
    await expect(page.locator('#vault-unlock-pass')).toBeVisible();
    await page.locator('#vault-unlock-pass').fill('master-pass-1');
    await page.locator('[data-action="vault-unlock"]').click();
    await expect(page.locator('#vault-sheet')).toHaveCount(0);
    await expect.poll(async () => (await callsOf(page, 'vault_fill_active')).length).toBe(1);
    await expect(page.locator('.toast-title').last()).toHaveText('已填充当前页面');
  });

  test('手动填充当前页面会关闭面板并调用填充', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      vault: { initialized: true, unlocked: true, entries: [entry()] },
      vaultFillCount: 2,
    });
    await openVaultFromSettings(page);
    await page.locator('[data-action="vault-fill"]').click();
    await expect(page.locator('#vault-sheet')).toHaveCount(0);
    await expect.poll(async () => (await callsOf(page, 'vault_fill_active')).length).toBe(1);
    await expect(page.locator('.toast-title').last()).toHaveText('已填充当前页面');
  });

  test('自动填充未匹配到表单时给出提示', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      vault: { initialized: true, unlocked: true, entries: [entry()] },
      vaultFillCount: 0,
    });
    await openVaultFromSettings(page);
    await page.locator('[data-action="vault-fill"]').click();
    await expect(page.locator('.toast-title').last()).toHaveText('未找到可填充的表单');
  });

  test('保险库锁定事件会把打开的面板切回解锁界面并刷新设置卡片', async ({ page }) => {
    await boot(page, makeSnapshot(), { vault: { initialized: true, unlocked: true, entries: [entry()] } });
    await openVaultFromSettings(page);
    await expect(page.locator('.vault-row')).toHaveCount(1);
    await page.evaluate(() => {
      window.__mock.state.vault.unlocked = false;
      for (const cb of window.__mock.state.listeners['vault-changed'] || [])
        cb({
          payload: {
            available: true,
            initialized: true,
            unlocked: false,
            os_unlock: false,
            os_backend: '',
            has_recovery: true,
            auto_lock_minutes: 15,
            entry_count: 1,
            platform_os: 'keychain',
            retry_after_secs: 0,
          },
        });
      for (const cb of window.__mock.state.listeners['vault-locked'] || []) cb({ payload: null });
    });
    await expect(page.locator('#vault-unlock-pass')).toBeVisible();
    await page.keyboard.press('Escape');
    await page.locator('[data-action="open-settings"]').click();
    await expect(page.locator('#s-vault-card')).toContainText('密码保险库 · 已锁定');
  });
});


test.describe('密码保险库 · 页面内右上角保存提示', () => {
  const path = require('path');
  const AUTOFILL_JS = path.join(__dirname, '../../src/rust/vault/autofill.js');

  async function bootToastPage(page) {
    await page.route('**/vault-fixture.html', (route) =>
      route.fulfill({
        status: 200,
        contentType: 'text/html; charset=utf-8',
        body: `<!doctype html><html><head><meta charset="utf-8"><title>Fixture</title></head>
<body><button id="under">underlying</button><button id="under2">underlying2</button>
<script>window.__clicks=0;document.querySelector('#under').addEventListener('click',()=>window.__clicks++);</script>
</body></html>`,
      })
    );
    // Simulate the Rust shell denying pinea-bridge:// new-window requests:
    // autofill.js sends bridge messages with window.open(url, '_blank'); in
    // plain Chrome that would open a real popup (or hang on the unknown
    // protocol), so stub window.open and collect the decoded payloads. Pin a
    // non-Linux UA so the script always picks the window.open transport.
    const fs = require('fs');
    const src = fs.readFileSync(AUTOFILL_JS, 'utf8');
    await page.addInitScript({
      content: `
        Object.defineProperty(navigator, 'userAgent', { get: () => 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0.0.0' });
        window.open = function (url) {
          url = String(url || '');
          const prefix = 'pinea-bridge://vault?d=';
          if (url.indexOf(prefix) !== 0) return null;
          try {
            (window.__bridge = window.__bridge || []).push(JSON.parse(decodeURIComponent(url.slice(prefix.length))));
          } catch (e) {}
          return null;
        };
      `,
    });
    await page.addInitScript({ content: src });
    await page.goto('http://127.0.0.1:4173/vault-fixture.html');
    await page.waitForFunction(() => !!window.__qzVault);
  }

  test('右上角展示提示且不阻断页面操作，保存成功后自动收起', async ({ page }) => {
    await bootToastPage(page);
    await page.evaluate(() =>
      window.__qzVault.showSave({
        token: 'vs_1',
        mode: 'save',
        origin: 'https://example.com',
        host: 'example.com',
        username: 'alice',
        locked: false,
        canOsUnlock: false,
      })
    );
    const host = page.locator('[data-pinea-vault="save"]');
    await expect(host).toBeVisible();
    await expect(page.locator('[data-pinea-vault="save"] .title')).toHaveText('保存密码到保险库？');
    await expect(page.locator('[data-pinea-vault="save"] .sub')).toHaveText('example.com · alice');
    await expect(page.locator('[data-pinea-vault="save"] .btn.primary')).toHaveText('保存密码');

    // 右上角定位，且页面其余区域仍可交互（无全屏遮罩）
    const box = await page.locator('[data-pinea-vault="save"] .card').boundingBox();
    expect(box.width).toBeLessThan(360);
    expect(box.y).toBeLessThan(30);
    expect(box.x + box.width).toBeGreaterThan(1280 - 30);
    await page.locator('#under').click();
    expect(await page.evaluate(() => window.__clicks)).toBe(1);

    await page.locator('[data-pinea-vault="save"] [data-save-act="confirm"]').click();
    await expect(page.locator('[data-pinea-vault="save"] .btn.primary')).toHaveText('保存中…');
    await page.evaluate(() => window.__qzVault.saveResult('vs_1', { ok: true, done: true, updated: false }));
    await expect(page.locator('[data-pinea-vault="save"] .title')).toHaveText('已保存密码');
    await expect(host).toHaveCount(0, { timeout: 3500 });
  });

  test('锁定态提示解锁并保存，更新成功后显示已更新密码', async ({ page }) => {
    await bootToastPage(page);
    await page.evaluate(() =>
      window.__qzVault.showSave({
        token: 'vs_2',
        mode: 'update',
        origin: 'https://example.com:8443',
        host: 'example.com',
        username: 'alice',
        locked: true,
        canOsUnlock: true,
      })
    );
    await expect(page.locator('[data-pinea-vault="save"] .title')).toHaveText('更新已保存的密码？');
    await expect(page.locator('[data-pinea-vault="save"] .sub')).toHaveText('example.com:8443 · alice');
    await expect(page.locator('[data-pinea-vault="save"] .hint')).toHaveText('保险库已锁定，解锁后保存');
    await expect(page.locator('[data-pinea-vault="save"] .btn.primary')).toHaveText('解锁并保存');
    await page.locator('[data-pinea-vault="save"] [data-save-act="unlock"]').click();
    await expect(page.locator('[data-pinea-vault="save"] .btn.primary')).toHaveText('解锁中…');
    await page.evaluate(() => window.__qzVault.saveResult('vs_2', { ok: true, done: true, updated: true }));
    await expect(page.locator('[data-pinea-vault="save"] .title')).toHaveText('已更新密码');
  });

  test('保存失败回落锁定态并展示错误，关闭按钮可收起提示', async ({ page }) => {
    await bootToastPage(page);
    await page.evaluate(() =>
      window.__qzVault.showSave({
        token: 'vs_3',
        mode: 'save',
        origin: 'https://example.com',
        host: 'example.com',
        username: 'bob',
        locked: false,
        canOsUnlock: false,
      })
    );
    await page.locator('[data-pinea-vault="save"] [data-save-act="confirm"]').click();
    await page.evaluate(() => window.__qzVault.saveResult('vs_3', { ok: false, locked: true, msg: '' }));
    await expect(page.locator('[data-pinea-vault="save"] .btn.primary')).toHaveText('解锁并保存');
    await expect(page.locator('[data-pinea-vault="save"] .hint')).toBeVisible();
    await expect(page.locator('[data-pinea-vault="save"] .btn.primary')).toBeEnabled();

    await page.locator('[data-pinea-vault="save"] [data-save-act="unlock"]').click();
    await page.evaluate(() => window.__qzVault.saveResult('vs_3', { ok: false, locked: true, msg: '系统验证未完成' }));
    await expect(page.locator('[data-pinea-vault="save"] .msg')).toHaveText('系统验证未完成');
    await expect(page.locator('[data-pinea-vault="save"] .btn.primary')).toBeEnabled();

    await page.locator('[data-pinea-vault="save"] .btn[data-save-act="dismiss"]').click();
    await expect(page.locator('[data-pinea-vault="save"]')).toHaveCount(0);
    await expect
      .poll(() => page.evaluate(() => window.__bridge || []))
      .toContainEqual(expect.objectContaining({ t: 'save', token: 'vs_3', action: 'dismiss' }));
  });
});

test.describe('密码保险库 · 同源 iframe 登录表单（阿里云邮箱等）', () => {
  const path = require('path');
  const fs = require('fs');
  const AUTOFILL_JS = path.join(__dirname, '../../src/rust/vault/autofill.js');

  const FRAME_HTML = `<!doctype html><html><head><meta charset="utf-8"><title>Frame Login</title></head>
<body><form id="lf" action="/welcome.html" method="get"
  onsubmit="event.preventDefault(); window.__submitted=(window.__submitted||0)+1;
    setTimeout(function(){ var p=document.querySelector('#fp'); if(p) p.remove(); }, 150);">
<input id="fu" type="text" autocomplete="username">
<input id="fp" type="password" autocomplete="current-password">
<button id="fb" type="submit">Sign in</button>
</form></body></html>`;

  const topHtml = (src) => `<!doctype html><html><head><meta charset="utf-8"><title>Iframe Fixture</title></head>
<body style="margin:0"><iframe id="login-frame" src="${src}" style="width:420px;height:240px;border:0"></iframe></body></html>`;

  async function bootIframePage(page, opts = {}) {
    const src = opts.crossOrigin ? 'http://localhost:4173/vault-frame-fixture.html' : '/vault-frame-fixture.html';
    await page.route('**/vault-iframe-fixture.html', (route) =>
      route.fulfill({ status: 200, contentType: 'text/html; charset=utf-8', body: topHtml(src) })
    );
    await page.route('**/vault-frame-fixture.html', (route) =>
      route.fulfill({ status: 200, contentType: 'text/html; charset=utf-8', body: FRAME_HTML })
    );
    const scriptSrc = fs.readFileSync(AUTOFILL_JS, 'utf8');
    await page.addInitScript({
      content: `
        Object.defineProperty(navigator, 'userAgent', { get: () => 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0.0.0' });
        window.open = function (url) {
          url = String(url || '');
          const prefix = 'pinea-bridge://vault?d=';
          if (url.indexOf(prefix) !== 0) return null;
          try {
            (window.__bridge = window.__bridge || []).push(JSON.parse(decodeURIComponent(url.slice(prefix.length))));
          } catch (e) {}
          return null;
        };
      `,
    });
    await page.addInitScript({ content: scriptSrc });
    await page.goto('http://127.0.0.1:4173/vault-iframe-fixture.html');
    await page.waitForFunction(() => !!window.__qzVault);
    const frame = page.frame({ url: /vault-frame-fixture\.html/ });
    await frame.waitForSelector('#fp');
    // 顶层脚本按 600ms 周期发现并挂载同源子框架。
    await page.waitForTimeout(900);
    return frame;
  }

  test('子框架内聚焦触发查询并可在顶层展示下拉，手动填充写回子框架表单', async ({ page }) => {
    const frame = await bootIframePage(page);
    await frame.locator('#fp').click();
    await expect
      .poll(() => page.evaluate(() => (window.__bridge || []).filter((m) => m.t === 'q').length))
      .toBeGreaterThan(0);

    const qid = await page.evaluate(() => (window.__bridge || []).filter((m) => m.t === 'q').pop().id);
    await page.evaluate(
      (id) =>
        window.__qzVault.receive(id, {
          entries: [{ id: 've-1', domain: 'qiye.aliyun.com', username: 'alice' }],
        }),
      qid
    );
    // 下拉宿主节点渲染在顶层文档，而不是子框架文档里。
    await expect
      .poll(() => page.evaluate(() => document.querySelectorAll('[data-pinea-vault="1"]').length))
      .toBe(1);

    const ok = await page.evaluate(() =>
      window.__qzVault.fillNow([
        { id: 've-1', domain: 'qiye.aliyun.com', username: 'alice', password: 'pw-from-vault' },
      ])
    );
    expect(ok).toBe(true);
    await expect(frame.locator('#fu')).toHaveValue('alice');
    await expect(frame.locator('#fp')).toHaveValue('pw-from-vault');
  });

  test('子框架内提交登录回传凭据，登录成功后发出 login-ok', async ({ page }) => {
    const frame = await bootIframePage(page);
    await frame.locator('#fu').fill('alice');
    await frame.locator('#fp').fill('secret-9');
    await page.evaluate(() => { window.__bridge = []; });
    await frame.locator('#fb').click();

    await expect
      .poll(() => page.evaluate(() => window.__bridge || []))
      .toContainEqual(expect.objectContaining({ t: 'cred', u: 'alice', p: 'secret-9' }));
    // 模拟登录成功后子框架卸载密码框（未发生顶层导航）。
    await expect
      .poll(() => page.evaluate(() => window.__bridge || []))
      .toContainEqual(expect.objectContaining({ t: 'login-ok' }));
  });

  test('跨源 iframe 内的登录表单不触发任何凭据采集或查询', async ({ page }) => {
    const frame = await bootIframePage(page, { crossOrigin: true });
    await frame.locator('#fu').fill('alice');
    await frame.locator('#fp').fill('secret-9');
    await frame.locator('#fp').click();
    await frame.locator('#fb').click();
    await page.waitForTimeout(1200);
    expect(await page.evaluate(() => (window.__bridge || []).length)).toBe(0);
  });
});
