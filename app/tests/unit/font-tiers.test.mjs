import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// app.js FONT_TIERS and Rust db::font_px_of / normalize_font_size must stay in
// sync: the UI highlights a tier while Rust applies the matching shell/page zoom.
const here = path.dirname(fileURLToPath(import.meta.url));
const appJs = fs.readFileSync(path.resolve(here, '../../ui/app.js'), 'utf8');
const dbRs = fs.readFileSync(path.resolve(here, '../../src-tauri/src/db.rs'), 'utf8');

function parseUiTiers() {
  const m = appJs.match(/const FONT_TIERS = \[([\s\S]*?)\];/);
  assert.ok(m, 'FONT_TIERS not found in app.js');
  const tiers = [];
  for (const line of m[1].split('\n')) {
    const t = line.match(/\['([a-z]+)',\s*'([^']+)',\s*(\d+)\]/);
    if (t) tiers.push({ key: t[1], label: t[2], px: Number(t[3]) });
  }
  return tiers;
}

test('UI 字号档位为小/标准/大/更大 四档，像素 14/16/18/20', () => {
  const tiers = parseUiTiers();
  assert.deepEqual(
    tiers.map((t) => [t.key, t.label, t.px]),
    [
      ['small', '小', 14],
      ['standard', '标准', 16],
      ['large', '大', 18],
      ['larger', '更大', 20],
    ]
  );
});

test('Rust 字号映射与 UI 档位一致', () => {
  const tiers = parseUiTiers();
  assert.match(dbRs, /pub fn normalize_font_size\(value: &str\) -> String \{\s*match value \{\s*FONT_SIZE_SMALL \| FONT_SIZE_LARGE \| FONT_SIZE_LARGER => value\.to_string\(\),/);
  for (const t of tiers) {
    const constName = `FONT_SIZE_${t.key.toUpperCase()}`;
    assert.ok(
      dbRs.includes(`pub const ${constName}: &str = "${t.key}";`),
      `db.rs missing ${constName} = "${t.key}"`
    );
    const mapped =
      dbRs.includes(`${constName} => ${t.px}.0,`) ||
      // standard is the default arm (`_ => 16.0`) in font_px_of
      (t.key === 'standard' && dbRs.includes('_ => 16.0,'));
    assert.ok(mapped, `db.rs font_px_of missing ${constName} => ${t.px}.0`);
  }
  // 默认档位为 standard，对应 16px 浏览器默认字号；外壳与网页共用同一基准。
  assert.match(dbRs, /FONT_SIZE_STANDARD\.to_string\(\)/);
  assert.match(dbRs, /unwrap_or_else\(\|\| FONT_SIZE_STANDARD\.into\(\)\)/);
  assert.match(dbRs, /pub const BASE_FONT_PX: f64 = 16\.0;/);
  assert.match(dbRs, /font_px_of\(tier\) \/ BASE_FONT_PX/);
});
