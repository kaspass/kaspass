// The creator dashboard, signed in, in a real browser: stream mode hides every private detail on
// every tab, and the update 92 fixes hold (date boxes line up, no "Mainnet" badge on test
// networks' look, plan parts with their own fills, the holder discount in Prices & sales), and
// Give a membership's Plan choice and period names (95), the update 97 dashboard fixes, update 98's badges and Plans tab on a phone,
// update 99's badge previews, early-price date, "All plans" on Members, skip link and phone layouts,
// update 101's Get started guide, locked-in list and second press before creating a plan, and
// update 105's Members and Activity (who paid, filter, dates, sorting), Your own wallets and the chain banner,
// and update 106's anonymous daily counts and the Members and Activity redesign (plain headers, columns that fit).
// Run by dev/check.sh against the local simulated site, after dev/pages.js.
//
// Signing in: a stand-in for Kaspire signs the sign-in message with the simulator's creator test
// key (0x11 repeated), the same way Kaspire does (KIP-5: a Schnorr signature over
// blake2b-256 keyed "PersonalMessageSigningHash"). Nothing here touches a real wallet.
const { chromium } = require('playwright');
// @noble/curves and @noble/hashes (npm install @noble/curves @noble/hashes); version 2 names its files with .js.
const req2 = (a, b) => { try { return require(a); } catch { return require(b); } };
const { schnorr } = req2('@noble/curves/secp256k1.js', '@noble/curves/secp256k1');
const { blake2b } = req2('@noble/hashes/blake2.js', '@noble/hashes/blake2b');
// As "localhost": the simulator serves KasPass's own home page on 127.0.0.1 and a creator's site
// (membership page and dashboard, one origin) on any other name.
const S = (process.argv[2] || 'http://127.0.0.1:8790').replace('127.0.0.1', 'localhost');
const SHOTS = process.env.KASPASS_SHOTS || '';
let ok = true;
const check = (name, cond, extra) => { ok = ok && !!cond; console.log((cond ? 'PASS ' : 'FAIL ') + name + (!cond && extra !== undefined ? '   ' + JSON.stringify(extra).slice(0, 600) : '')); };
const KEY = new Uint8Array(32).fill(0x11);
const sign = (message) => {
  const h = blake2b(new TextEncoder().encode(message), { dkLen: 32, key: new TextEncoder().encode('PersonalMessageSigningHash') });
  return Buffer.from(schnorr.sign(h, KEY)).toString('hex');
};

// In the page: every piece of text a viewer could read, that looks private (dev/leaks.js).
const leaks = require('./leaks.js');

(async () => {
  const b = await chromium.launch(process.env.KASPASS_CHROME ? { executablePath: process.env.KASPASS_CHROME } : {});
  const ctx = await b.newContext({ viewport: { width: 1366, height: 900 } });
  await ctx.exposeBinding('kpSign', (_src, message) => sign(message));
  await ctx.addInitScript(() => {
    const me = async () => (await (await fetch('/v1/tier')).json()).creator_address;
    window.kaspire = {
      isKaspire: true,
      request: async ({ method, params }) => {
        (window.kpCalls = window.kpCalls || []).push(method);
        if (method === 'getAccounts' || method === 'requestAccounts') return [await me()];
        if (method === 'signMessage') return { signature: await window.kpSign(params.message) };
        throw new Error('not in this test: ' + method);
      },
    };
  });
  const p = await ctx.newPage();
  const errs = []; p.on('pageerror', (e) => errs.push(e.message));
  // GET /v1/owner (94): the site's current owner, its owner record, vault and plans, no backup wallet.
  await p.goto(S + '/v1/health');
  const own = await p.evaluate(async () => {
    const o = await (await fetch('/v1/owner')).json();
    const t = await (await fetch('/v1/tier')).json();
    const l = await (await fetch('/v1/levels')).json();
    return { o, creator: t.creator_address, vaults: [...new Set(l.levels.map((x) => x.vault))], ids: l.levels.map((x) => x.level), network: l.network };
  });
  check('/v1/owner: names the owner (the creator, on a site never handed over)', own.o.owner === own.creator, own.o);
  check('/v1/owner: the vault is the one /v1/levels shows for every plan', own.vaults.length === 1 && own.o.vault === own.vaults[0], [own.o.vault, own.vaults]);
  check('/v1/owner: lists the same plans, the record id and the network', JSON.stringify(own.o.levels) === JSON.stringify(own.ids) && /^[0-9a-f]{64}$/.test(own.o.record_id) && own.o.network === own.network, own.o);
  check('guide: explains Kaspa Vision\'s KasPass tab and what it reads from /v1/owner (96)', await p.evaluate(async () => { const g = await (await fetch('/guide')).text(); return g.includes("Kaspa Vision's KasPass tab") && g.includes('one site per vault'); }));
  // Update 100: record_state, and the SDK's reference functions rebuild it all from the chain's rules.
  const addrs = JSON.stringify(own.o).match(/kaspa(?:test)?:[a-z0-9]{20,}/g) || [];
  const st = own.o.record_state || {};
  check('/v1/owner: no backup wallet in it (its hash only; every address is the owner, the vault or the record)', !('recovery' in own.o) && addrs.every((a) => [own.o.owner, own.o.vault, st.record_address].includes(a)), addrs);
  const sdk = await import(require('url').pathToFileURL(require('path').resolve(__dirname, '../sdk/kaspass.js')).href);
  check('/v1/owner: record_state has both hashes, different, as 64 hex (100)', /^[0-9a-f]{64}$/.test(st.owner_hash || '') && /^[0-9a-f]{64}$/.test(st.recovery_hash || '') && st.owner_hash !== st.recovery_hash, st);
  check('SDK ownerHash(owner) is record_state.owner_hash (100)', sdk.ownerHash(own.o.owner) === st.owner_hash, [sdk.ownerHash(own.o.owner), st.owner_hash]);
  check('SDK recordAddress(hashes) is record_state.record_address (100)', sdk.recordAddress(st.owner_hash, st.recovery_hash, own.o.network) === st.record_address, st);
  check('SDK vaultAddress(record_id) is the vault every plan pays (100)', sdk.vaultAddress(own.o.record_id, own.o.network) === own.o.vault, [sdk.vaultAddress(own.o.record_id, own.o.network), own.o.vault]);
  await p.goto(S + '/dashboard');
  await p.click('#signin');
  await p.waitForSelector('#creatorArea:not(.hidden)', { timeout: 30000 });
  await p.waitForTimeout(4000);
  check('dashboard: signs in with the creator test key', await p.isVisible('#creatorArea'));

  // ---- The fixes, with stream mode off ----
  check('no "Mainnet" badge logic: a test network still shows its badge', (await p.textContent('#net')).includes('Testnet'));
  await p.click('#tabs [data-tab="promos"]'); await p.waitForTimeout(1500);
  if (await p.isVisible('#prStart')) {
    const tops = await p.$$eval('#prStart, #prEnd, #prMax', (els) => els.map((e) => Math.round(e.getBoundingClientRect().top)));
    check('promotions: the Starts, Ends and Most free months boxes line up', new Set(tops).size === 1, tops);
    if (SHOTS) await p.locator('#promoPanel').screenshot({ path: SHOTS + '/promo-dates.png' });
  } else console.log('SKIP promotions: no promotion panel on this site');
  check('promotions: the holder discount is no longer in the fees wallet panel', !(await p.$('#v4Panel #dPct')));
  await p.click('#tabs [data-tab="prices"]'); await p.waitForTimeout(1200);
  check('prices & sales: the holder discount is here', !!(await p.$('[data-pane="prices"] #dPct')));
  const saleTitle = await p.textContent('#saleTitle');
  const many = await p.evaluate(() => (data.levels || []).length);
  check('run a sale: names the plan when there are several', many > 1 ? /Run a sale on ./.test(saleTitle) && (await p.isVisible('#sAllBox')) : saleTitle === 'Run a sale', [saleTitle, many]);
  if (SHOTS) await p.locator('[data-pane="prices"]').screenshot({ path: SHOTS + '/prices.png' });
  // Give a membership (95): the paid period is named from the plan, and the form has its own Plan choice.
  await p.click('#tabs [data-tab="members"]'); await p.waitForTimeout(1000);
  const names = await p.evaluate(() => typeof periodName === 'function' ? [365, 366, 30, 7, 1, 10].map((d) => periodName(d * 86400000)).concat(periodName(600000)) : null);
  check('give a membership: periods are named from the plan (One year, One month, One week, One day, 10 days)', JSON.stringify(names) === JSON.stringify(['One year', 'One year', 'One month', 'One week', 'One day', '10 days', 'One month']), names);
  const paid = await p.evaluate(() => { const o = [...document.querySelectorAll('#gKind option')].find((x) => x.value === 'monthly'); return o ? [o.text, periodName(card.settings.period_ms)] : null; });
  check('give a membership: the paid choice starts with the plan\'s period', !paid || paid[0].startsWith(paid[1] + ' ('), paid);
  const gp = await p.evaluate(() => { const s = document.getElementById('gPlan'); return s ? { shown: !document.getElementById('gPlanBox').classList.contains('hidden'), ids: [...s.options].map((o) => o.value), names: [...s.options].map((o) => o.text), value: s.value, levels: (data.levels || []).map((l) => l.covenant_id), want: (data.levels || []).map((l) => taxFill(l.name)), level: LEVEL || (data.levels[0] || {}).covenant_id } : null; });
  check('give a membership: a Plan choice in the form, listing every plan when there are several', gp && (many > 1 ? gp.shown && JSON.stringify(gp.ids) === JSON.stringify(gp.levels) && JSON.stringify(gp.names) === JSON.stringify(gp.want) && gp.value === gp.level : !gp.shown), gp);
  if (gp && many > 1) {
    const first = gp.value, second = gp.ids.find((x) => x !== first);
    await p.selectOption('#gPlan', second); await p.waitForTimeout(2500);
    const after = await p.evaluate(() => ({ level: LEVEL, card: card.covenant_id, on: (document.querySelector('#levelBtns button.on') || {}).textContent, value: document.getElementById('gPlan').value, go: document.getElementById('gGo').disabled }));
    check('give a membership: choosing a plan in the form switches the whole page to it, and Give it works again', after.level === second && after.card === second && after.value === second && !after.go && after.on === (await p.evaluate((id) => data.levels.find((l) => l.covenant_id === id).name, second)), after);
    await p.click('#levelBtns button:not(.on):not(.allbtn)'); await p.waitForTimeout(2500);
    check('give a membership: the picker at the top moves the form\'s Plan choice too', await p.evaluate(() => document.getElementById('gPlan').value === (LEVEL || data.levels[0].covenant_id)));
  } else console.log('SKIP give a membership plan switch: one plan on this site');
  // Update 97 (UI88 M13): "Start sale" starts nothing on the first press, and the percent is only an example.
  await p.click('#tabs [data-tab="prices"]'); await p.waitForTimeout(800);
  const sp = await p.evaluate(() => ({ v: document.getElementById('sPct').value, ph: document.getElementById('sPct').placeholder, sale: !!data.sale }));
  check('run a sale: percent off starts empty, with 20 only as an example (97)', sp.v === '' && sp.ph === '20', sp);
  if (!sp.sale) {
    await p.fill('#sPct', '15'); await p.click('#sGo'); await p.waitForTimeout(1200);
    const t = await p.textContent('#sGo');
    const on = await p.evaluate(async () => !!(await (await fetch(L('/v1/creator?session=' + encodeURIComponent(session)))).json()).sale);
    check('run a sale: the first press asks for a second, naming the discount, and starts nothing (97, UI88 M13)', /^Press again to start 15% off ./.test(t) && !on, [t, on]);
    await p.fill('#sPct', '16'); await p.waitForTimeout(100);
    check('run a sale: changing the form puts the button back', (await p.textContent('#sGo')) === 'Start sale');
    await p.fill('#sPct', '');
  } else console.log('SKIP start sale: a sale is already on');
  // Update 98: a plan's badges. Automatic until edited; the creator's own list (up to 3, in six
  // colours) replaces them, in /v1/levels and on the card; "Back to automatic" undoes it.
  await p.click('#tabs [data-tab="levels"]'); await p.waitForTimeout(1500);
  const lvl = async () => p.evaluate(async () => { const id = data.level.covenant_id; return (await (await fetch('/v1/levels')).json()).levels.find((x) => x.level === id); });
  const b0 = await lvl();
  check('badges: automatic until edited (98)', b0.badges_custom === false && Array.isArray(b0.badges) && /Automatic for now|No badge on this plan/.test(await p.textContent('#badgeNote')), [b0.badges, b0.badges_custom]);
  await p.click('#badgeAdd'); await p.waitForTimeout(300);
  const rows0 = await p.$$eval('#badgeRows .brow', (r) => r.length);
  await p.fill('#badgeRows .brow:last-child input', '  Most   popular ');
  await p.selectOption('#badgeRows .brow:last-child select.btone', 'gold');
  if (rows0 < 3) { await p.click('#badgeAdd'); await p.waitForTimeout(200); await p.selectOption('#badgeRows .brow:last-child select:first-child', 'early'); await p.waitForTimeout(200); await p.selectOption('#badgeRows .brow:last-child select.btone', 'red'); }
  // The first badge row up: the text badge goes to the top.
  const n0 = await p.$$eval('#badgeRows .brow', (r) => r.length);
  check('badges: at most 3 rows, and "Add a badge" stops at 3', n0 <= 3 && (n0 < 3 || await p.$eval('#badgeAdd', (x) => x.disabled)), n0);
  if (SHOTS) { await p.locator('#badgeSet').scrollIntoViewIfNeeded(); await p.screenshot({ path: SHOTS + '/badges-editor.png' }); }
  await p.click('#lvNameGo'); await p.waitForTimeout(2500);
  const b1 = await lvl();
  const txt = (b1.badges || []).find((x) => x.kind === 'text');
  check('badges: the creator\'s list saved, cleaned, in /v1/levels, in its colour (98)', b1.badges_custom === true && txt && txt.text === 'Most popular' && txt.tone === 'gold' && b1.badge === 'Most popular' && !(b1.badges || []).some((x) => x.kind === 'early' && !b1.founding), b1.badges);
  const mp = await ctx.newPage();
  for (const st of ['kaspass', 'kaspa-vision']) {
    await mp.goto(`${S}/?style=${st}`); await mp.waitForTimeout(3500);
    const shown = await mp.evaluate((id) => { const c = [...document.querySelectorAll('#levelCards .lvl')].find((x) => x.querySelector('.cs-badges')); return c ? { chips: [...c.querySelectorAll('.cs-badges .cs-badge')].map((e) => [e.textContent, e.className, getComputedStyle(e).backgroundColor]), auto: !!c.querySelector('.cs-early, .cs-save') } : null; });
    if (SHOTS) await mp.screenshot({ path: `${SHOTS}/badges-card-${st}.png` });
    check(`badges: on the card in the ${st} style, gold, with no automatic badge beside them (98)`, !!shown && shown.chips[0][0] === 'Most popular' && /t-gold/.test(shown.chips[0][1]) && shown.chips[0][2] === 'rgb(242, 200, 107)' && !shown.auto, shown);
  }
  // Hiding the automatic badges on a plan with an early price: an empty list.
  const earlyPlan = await p.evaluate(async () => { const ls = (await (await fetch('/v1/levels')).json()).levels; const t = ls.find((x) => x.founding); return t ? t.level : null; });
  if (earlyPlan) {
    const post = (body) => p.evaluate(async (b) => (await fetch(L('/v1/creator/badges'), { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ session, covenant_id: b.id, ...b.x }) })).status, body);
    const st = await post({ id: earlyPlan, x: { badges: [] } });
    await mp.goto(`${S}/?style=kaspa-vision`); await mp.waitForTimeout(3500);
    const tax = await mp.evaluate(async (id) => { const l = (await (await fetch('/v1/levels')).json()).levels.find((x) => x.level === id); const cards = [...document.querySelectorAll('#levelCards .lvl')]; return { custom: l.badges_custom, n: l.badges.length, early: cards.some((c) => c.querySelector('.cs-early')) }; }, earlyPlan);
    check('badges: an empty list hides the automatic early-price badge (98)', st === 200 && tax.custom === true && tax.n === 0 && !tax.early, [st, tax]);
    await post({ id: earlyPlan, x: { automatic: true } });
    const back = await p.evaluate(async (id) => { const l = (await (await fetch('/v1/levels')).json()).levels.find((x) => x.level === id); return { custom: l.badges_custom, early: l.badges.some((b) => b.kind === 'early' && b.until_ms) }; }, earlyPlan);
    check('badges: back to automatic brings the early-price badge back', back.custom === false && back.early, back);
  } else console.log('SKIP badges on a plan with an early price: none in this simulator');
  await mp.close();
  await p.click('#badgeAuto'); await p.waitForTimeout(300); await p.click('#lvNameGo'); await p.waitForTimeout(2500);
  const b2 = await lvl();
  check('badges: "Back to automatic" in the dashboard undoes the list (98)', b2.badges_custom === false && b2.badge === '', b2);
  // Update 99: each badge row previews itself in its colour, and follows typing and the colour box.
  await p.click('#badgeAdd'); await p.waitForTimeout(400);
  await p.fill('#badgeRows .brow:last-child input', 'Best pick');
  await p.selectOption('#badgeRows .brow:last-child select.btone', 'green'); await p.waitForTimeout(150);
  const pv = await p.evaluate(() => [...document.querySelectorAll('#badgeRows .brow')].map((r) => { const c = r.querySelector('.bprow .bprev'); return c ? [c.textContent, c.className, getComputedStyle(c).backgroundColor, Math.round(c.getBoundingClientRect().height)] : null; }));
  check('badges: a colour preview in every editor row, following the words and colour, chip-sized (99)', pv.length > 0 && pv.every((x) => x && x[3] <= 30) && pv.every(Boolean) && pv[pv.length - 1][0] === 'Best pick' && /t-green/.test(pv[pv.length - 1][1]) && pv[pv.length - 1][2] === 'rgb(60, 207, 126)', pv);
  if (SHOTS) { await p.locator('#badgeSet').scrollIntoViewIfNeeded(); await p.screenshot({ path: SHOTS + '/badges-preview.png' }); }
  await p.click('#badgeAuto'); await p.waitForTimeout(300); await p.evaluate(() => { badgeDirty = false; });
  // Update 99: the early price's date in the site's time zone. The simulator's ends at midnight UTC
  // (so the site's zone is UTC): a visitor in Tokyo sees the creator's Dec 31, not their own Jan 1.
  const ep = await p.evaluate(async () => (await (await fetch('/v1/levels')).json()).levels.find((x) => x.founding));
  if (ep) {
    check('early price: /v1/levels gives the site\'s time zone, and the badge text is that day (99)', ep.founding.tz_min === 0 && ep.badges.some((b) => b.kind === 'early' && b.tz_min === 0 && /Dec 31, 2099$/.test(b.text)), [ep.founding, ep.badges]);
    const tk = await b.newContext({ viewport: { width: 1280, height: 900 }, timezoneId: 'Asia/Tokyo', locale: 'en-US' });
    const tp = await tk.newPage();
    await tp.goto(`${S}/?style=kaspa-vision`); await tp.waitForTimeout(3500);
    const days = await tp.evaluate(() => [...document.querySelectorAll('.cs-early, .cs-badge')].map((e) => e.textContent).filter((t) => /Early price until/.test(t)));
    check('early price: a visitor in Tokyo sees the site\'s day on the card (Dec 31, 2099), not their own (99)', days.length > 0 && days.every((t) => /Dec 31, 2099/.test(t)), days);
    await tk.close();
    // The dashboard sends the creator's time zone with the date (caught before it reaches the server).
    let sent = null;
    await p.route(/\/v1\/creator\/level-price/, (r) => { sent = JSON.parse(r.request().postData() || '{}'); r.fulfill({ status: 400, body: 'test' }); });
    await p.evaluate(() => showTab('prices')); await p.waitForTimeout(600);
    if (await p.isVisible('#vpFound')) {
      await p.evaluate(() => { const a = Number(document.getElementById('vpAmount').value) || 10; document.getElementById('vpFound').value = String(Math.max(0.5, a / 2)); document.getElementById('vpFoundUntil').value = '2099-12-31'; });
      await p.click('#vpGo'); await p.waitForTimeout(800);
      check('early price: the dashboard sends the creator\'s time zone with the end date (99)', !!sent && typeof sent.founding_tz_min === 'number' && sent.founding_tz_min === await p.evaluate((u) => -new Date(u - 1).getTimezoneOffset(), sent.founding_until_ms), sent);
      check('early price: the zone\'s name goes with it, from the creator\'s browser (104)', !!sent && sent.founding_zone === await p.evaluate(() => Intl.DateTimeFormat().resolvedOptions().timeZone), sent);
    } else console.log('SKIP early price form: not shown');
    await p.unroute(/\/v1\/creator\/level-price/);
  } else console.log('SKIP early price date: no plan with one in this simulator');
  // Update 104: card_spec in /v1/page while the site uses the "kaspa-vision" card style, generated
  // from the cards.css it serves (css_sha256 is that file's hash); gone again with another style.
  {
    const spec = await p.evaluate(async () => {
      const pg = await (await fetch('/v1/page')).json();
      const save = (style) => fetch('/v1/creator/page', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ session, tagline: pg.tagline, intro_html: pg.intro_html, links: pg.links, view: pg.view, show_count: pg.show_count, price_display: pg.price_display, hide_club: pg.hide_club, highlight: pg.highlight, card_style: style }) }).then((r) => r.status);
      const hex = async (u) => [...new Uint8Array(await crypto.subtle.digest('SHA-256', await (await fetch(u)).arrayBuffer()))].map((x) => x.toString(16).padStart(2, '0')).join('');
      const st = await save('kaspa-vision');
      const on = await (await fetch('/v1/page')).json();
      const css = await hex('/assets/cards.css'), dark = await hex('/assets/kaspa-mark-on-dark.svg'), light = await hex('/assets/kaspa-mark-on-light.svg');
      const st2 = await save(pg.card_style);
      const off = await (await fetch('/v1/page')).json();
      return { st, st2, before: pg.card_style, spec: on.card_spec || null, css, dark, light, offHas: 'card_spec' in off, offStyle: off.card_style };
    });
    const c = spec.spec;
    check('card_spec: present with the "kaspa-vision" style, version 1, its css_sha256 the served cards.css, the marks\' hashes (104)', spec.st === 200 && !!c && c.version === 1 && c.style === 'kaspa-vision' && c.css_sha256 === spec.css && c.mark.sha256 === spec.dark && c.mark.sha256_day === spec.light && c.sizes.amount === 36 && c.colors.night.accent === '#49EACB' && c.button.words === 'Choose this plan' && c.dates.format === 'MMM d, yyyy' && c.order[1] === 'name', { st: spec.st, c: c && { v: c.version, css: c.css_sha256, want: spec.css } });
    check('card_spec: gone again with another style (104)', spec.st2 === 200 && spec.offStyle === spec.before && !spec.offHas, spec);
  }
  // Update 99 (D78): "All plans" on Members, the first choice there; not on the other tabs.
  await p.evaluate(() => showTab('overview')); await p.evaluate(() => showTab('members')); await p.waitForTimeout(1200);
  if (many > 1) {
    const ma = await p.evaluate(() => ({ btn: !!document.querySelector('#levelBtns .allbtn.on'), plan: [...document.querySelectorAll('#members th')].some((t) => t.textContent === 'Plan'), rows: document.querySelectorAll('#members tr:has(td .mnote)').length, all: ALL && ALL.passes ? ALL.passes.length : -1, one: data.passes.length }));
    check('members: "All plans" is picked on Members, lists every plan\'s members with a Plan column (99, D78)', ma.btn && ma.plan && ma.rows === ma.all && ma.all >= ma.one, ma);
    await p.click('#levelBtns button:not(.allbtn)'); await p.waitForTimeout(1500);
    const m1 = await p.evaluate(() => ({ btn: !!document.querySelector('#levelBtns .allbtn.on'), plan: [...document.querySelectorAll('#members th')].some((t) => t.textContent === 'Plan'), rows: document.querySelectorAll('#members tr:has(td .mnote)').length, one: data.passes.length }));
    check('members: picking a plan shows only that plan', !m1.btn && !m1.plan && m1.rows === m1.one, m1);
    await p.click('#levelBtns .allbtn'); await p.waitForTimeout(500);
    await p.evaluate(() => showTab('prices')); await p.waitForTimeout(500);
    check('members: no "All plans" choice on the other tabs', await p.evaluate(() => !document.querySelector('#levelBtns .allbtn') && !!document.querySelector('#levelBtns button.on')));
  } else console.log('SKIP all plans on Members: one plan');
  // Update 99 (UI88 L10): the side menu comes before the content, and a skip link comes first.
  const kb = await p.evaluate(() => { const f = document.querySelector('a[href], button, input, select, textarea'); return { first: f && f.className, href: f && f.getAttribute('href'), target: !!document.getElementById('mainContent'), order: !!(document.getElementById('tabs').compareDocumentPosition(document.getElementById('mainContent')) & Node.DOCUMENT_POSITION_FOLLOWING) }; });
  check('keyboard: a "Skip to the content" link first, then the side menu, then the content (99, UI88 L10)', kb.first === 'skip' && kb.href === '#mainContent' && kb.target && kb.order, kb);
  // Update 98: the Plans tab on a phone-sized window.
  await p.setViewportSize({ width: 390, height: 844 }); await p.waitForTimeout(500);
  await p.evaluate(() => showTab('levels')); await p.waitForTimeout(800);
  const ph = await p.evaluate(() => {
    const seg = document.querySelector('#levelPick .seg');
    const bs = seg ? [...seg.querySelectorAll('button')].map((b) => b.getBoundingClientRect()) : [];
    const info = document.querySelector('#cardsT .pcard > div:nth-child(2)');
    return { segFits: !seg || seg.scrollWidth <= seg.clientWidth + 1, btnsIn: bs.every((r) => r.right <= innerWidth + 1 && r.left >= -1), info: info ? Math.round(info.getBoundingClientRect().width) : 0, flat: document.documentElement.scrollWidth <= innerWidth + 1 };
  });
  check('Plans tab on a phone: the plan picker wraps instead of running off the side, and each plan\'s name gets the full width (98)', ph.segFits && ph.btnsIn && ph.info >= 280 && ph.flat, ph);
  if (SHOTS) await p.screenshot({ path: SHOTS + '/plans-390.png' });
  await p.fill('#perks', 'One\nTwo\nThree\nFour\nFive\nSix');
  if (SHOTS) { await p.locator('#badgeSet').scrollIntoViewIfNeeded(); await p.click('#badgeAdd'); await p.waitForTimeout(300); await p.screenshot({ path: SHOTS + '/badges-editor-390.png' }); await p.click('#badgeAuto'); }
  const grow = await p.$eval('#perks', (t) => ({ sh: t.scrollHeight, ch: t.clientHeight }));
  check('"What it includes" grows to show every line (98)', grow.sh <= grow.ch + 2, grow);
  await p.evaluate(() => { $("perks").value = (data.level.perks || []).join("\n"); });
  const sp2 = await p.evaluate(() => { document.getElementById('wcOtherLine').classList.remove('hidden'); const d = getComputedStyle(document.getElementById('signPanel')).display; document.getElementById('wcOtherLine').classList.add('hidden'); return { d, other: !!document.getElementById('wcOther2') }; });
  check('signed in: no leftover sign-in box ("Not you?" is with Sign out) (98)', sp2.d === 'none' && sp2.other, sp2);
  // Update 99 (UI88 L12): on a phone each payment is two lines, date and what over the amounts.
  await p.evaluate(() => showTab('overview')); await p.waitForTimeout(600);
  // Two sample payments for the layout (the simulator has none yet); put back right after.
  await p.evaluate(() => { window.__sv = { e: data.events, a: ALL }; const now = Date.now(); data.events = [{ txid: 'aa11'.repeat(16), kind: 'monthly', owner_hash: 'bb22'.repeat(16), amount_sompi: 12077000000, fee_sompi: 241000000, creator_sompi: 11836000000, time_ms: now - 86400000 }, { txid: 'cc33'.repeat(16), kind: 'renew', owner_hash: 'bb22'.repeat(16), amount_sompi: 12077000000, fee_sompi: 241000000, creator_sompi: 11836000000, time_ms: now - 3600000 }]; ALL = null; render(); });
  const act = await p.evaluate(() => { const r = document.querySelector('#recent tr:has(td.a-date)'); if (!r) return null; const t = (c) => r.querySelector(c).getBoundingClientRect(); return { dateTop: Math.round(t('.a-date').top), whatTop: Math.round(t('.a-what').top), paidTop: Math.round(t('.a-paid').top), youTop: Math.round(t('.a-you').top), fee: getComputedStyle(r.querySelector('.a-fee')).display, h: Math.round(r.getBoundingClientRect().height) }; });
  if (act) check('activity on a phone: two lines per payment (99, UI88 L12)', Math.abs(act.dateTop - act.whatTop) < 4 && Math.abs(act.paidTop - act.youTop) < 4 && act.paidTop > act.dateTop + 8 && act.fee === 'none' && act.h < 90, act);
  else console.log('SKIP activity on a phone: no payments yet');
  if (SHOTS) { await p.locator('#recent').scrollIntoViewIfNeeded(); await p.screenshot({ path: SHOTS + '/activity-390.png' }); }
  await p.evaluate(() => { data.events = window.__sv.e; ALL = window.__sv.a; render(); });
  // Update 99 (UI88 L13): the promotion's "who qualifies" rows on a phone: every label above its field.
  await p.evaluate(() => showTab('promos')); await p.waitForTimeout(800);
  if (await p.isVisible('#promoPanel')) {
    if (!(await p.$('#prNeeds .prneed'))) { await p.click('#prAddNeed'); await p.waitForTimeout(200); }
    const st = await p.evaluate(() => { const row = document.querySelector('#prNeeds .prneed'); const w = row.clientWidth; const ls = [...row.querySelectorAll(':scope > label:not(.check)')].filter((l) => l.offsetParent); return { w, labels: ls.map((l) => Math.round(l.getBoundingClientRect().width)), inputs: ls.map((l) => { const f = l.querySelector('input, select'); return Math.round(f.getBoundingClientRect().width); }), tops: ls.map((l) => Math.round(l.getBoundingClientRect().top)), flat: document.documentElement.scrollWidth <= innerWidth + 1 }; });
    check('promotion form on a phone: each label on its own row with a full-width field (99, UI88 L13)', st.labels.length >= 3 && st.labels.every((x) => x >= st.w - 30) && st.inputs.every((x) => x >= st.w - 40) && new Set(st.tops).size === st.tops.length && st.flat, st);
    if (SHOTS) { await p.locator('#prNeeds').scrollIntoViewIfNeeded(); await p.screenshot({ path: SHOTS + '/promo-form-390.png' }); }
  } else console.log('SKIP promotion form on a phone: no promotion panel');
  await p.setViewportSize({ width: 1366, height: 900 }); await p.waitForTimeout(300);
  // Update 97 (UI88 M14): the side menu fits a 768 px high laptop, Themes and Sign out included.
  await p.setViewportSize({ width: 1366, height: 768 }); await p.waitForTimeout(500);
  const side = await p.evaluate(() => { const s = document.querySelector('.side'); const lo = document.getElementById('logout').getBoundingClientRect(); const th = document.querySelector('.sidefoot [data-go="settings"]').getBoundingClientRect(); return { fits: s.scrollHeight <= s.clientHeight + 1, logout: Math.round(lo.bottom), themes: Math.round(th.bottom), h: s.scrollHeight }; });
  check('side menu: Themes and Sign out fit on a 1366 x 768 laptop (97, UI88 M14)', side.fits && side.logout <= 768 && side.themes <= 768, side);
  if (SHOTS) await p.screenshot({ path: SHOTS + '/side-1366x768.png' });
  await p.setViewportSize({ width: 1366, height: 900 }); await p.waitForTimeout(300);
  await p.click('#tabs [data-tab="overview"]'); await p.waitForTimeout(800);
  const fills = await p.$$eval('#byPlanBar i', (els) => els.map((e) => e.className));
  check('members by plan: each part has its own fill', fills.length < 2 || new Set(fills).size === fills.length, fills);
  check('the tax line on payments', (await p.content()).includes("It isn't tax or legal advice"));

  // ---- Update 101: the "Get started" guide (WK100 W28) ----
  await p.evaluate(() => { try { localStorage.removeItem('kaspass.walk'); } catch {} });
  await p.reload(); await p.waitForSelector('#creatorArea:not(.hidden)', { timeout: 30000 }); await p.waitForTimeout(4000);
  const wk = await p.evaluate(() => {
    const vis = WALK.filter((s) => !(s.hide && s.hide()));
    const val = (v) => (typeof v === 'function' ? v() : v);
    return {
      ids: WALK.map((s) => s.id),
      targets: WALK.map((s) => ({ id: s.id, tab: s.tab, paneOk: !s.tab || !!document.querySelector(`[data-pane="${s.tab}"]`), target: !!document.getElementById(val(s.target)), focus: !s.focus || !val(s.focus) || !!document.getElementById(val(s.focus)) })),
      rows: [...document.querySelectorAll('#walkList li[data-walk]')].map((li) => li.querySelector('.ws').textContent),
      n: vis.length,
      now: Number(document.getElementById('walkMeter').getAttribute('aria-valuenow')),
      text: document.getElementById('walkMeter').getAttribute('aria-valuetext'),
      openBtn: !document.getElementById('walkOpen').classList.contains('hidden'),
      inOverview: !!document.querySelector('[data-pane="overview"] #walkCard'),
      bar: !document.getElementById('walkBar').classList.contains('hidden'),
    };
  });
  check('get started: eight steps in the table (101)', wk.ids.length === 8, wk.ids);
  check('get started: every step\'s tab and target exist', wk.targets.every((t) => t.paneOk && t.target && t.focus), wk.targets.filter((t) => !(t.paneOk && t.target && t.focus)));
  check('get started: one row per step, each Done, To do or Skipped in words, and the meter counts them', wk.rows.length === wk.n && wk.rows.every((r) => ['Done', 'To do', 'Skipped'].includes(r)) && wk.now === wk.rows.filter((r) => r !== 'To do').length && wk.text === `${wk.now} of ${wk.n} done`, wk);
  check('get started: the side menu button shows; on a selling site the bar stays shut until asked', wk.openBtn && !wk.bar, wk);
  check('get started: on a selling site the card sits on the Overview', wk.inOverview, wk);
  check('get started: the old "Still to set up" and "Get set up" lists are gone', await p.evaluate(() => !document.getElementById('setupPanel') && !document.getElementById('steps3')));
  // Show me, for every step: the right tab, the target on screen, focus in it, and the dashed ring.
  await p.click('#walkOpen'); await p.waitForTimeout(600);
  check('get started: the side menu button opens the bar', await p.isVisible('#walkBar'));
  for (const id of wk.ids) {
    if (['plan', 'sale', 'payouts'].includes(id)) continue; // their boxes only show on a new site (the empty-site run)
    const r = await p.evaluate(async (id) => {
      walkShow(id); await new Promise((f) => setTimeout(f, 400));
      const s = WALK.find((x) => x.id === id), val = (v) => (typeof v === 'function' ? v() : v);
      const t = document.getElementById(val(s.target)), ring = document.querySelector('.walk-here'), bar = document.getElementById('walkBar').getBoundingClientRect();
      const tr = (ring || t).getBoundingClientRect();
      const a = document.activeElement;
      return { tab: document.documentElement.dataset.tab, want: s.tab, ring: !!ring && (ring === t || ring.contains(t)), focus: !!a && (a === t || t.contains(a) || (!!ring && ring.contains(a))), onScreen: tr.top < innerHeight && tr.bottom > 0, belowBar: tr.top >= bar.bottom - 2 };
    }, id);
    check(`get started: Show me on "${id}" opens its tab, rings the box, puts it below the bar and focuses it`, r.tab === r.want && r.ring && r.focus && r.onScreen && r.belowBar, r);
    if (SHOTS) await p.screenshot({ path: `${SHOTS}/walk-${id}-1366.png` });
  }
  // Open, reload: back on. Close, reload: stays shut, the menu button stays.
  await p.reload(); await p.waitForSelector('#creatorArea:not(.hidden)', { timeout: 30000 }); await p.waitForTimeout(3500);
  check('get started: open, reload: the bar is back', await p.isVisible('#walkBar'));
  await p.click('#walkClose'); await p.waitForTimeout(300);
  check('get started: Close puts it away and focus goes to the menu button', !(await p.isVisible('#walkBar')) && await p.evaluate(() => document.activeElement && document.activeElement.id === 'walkOpen'));
  await p.reload(); await p.waitForSelector('#creatorArea:not(.hidden)', { timeout: 30000 }); await p.waitForTimeout(3500);
  check('get started: closed, reload: stays closed and the menu button shows', !(await p.isVisible('#walkBar')) && await p.isVisible('#walkOpen'));
  // Escape: from inside the bar it closes; from a form box it doesn't.
  await p.click('#walkOpen'); await p.waitForTimeout(400);
  await p.evaluate(() => { showTab('levels'); document.getElementById('perks').focus(); });
  await p.keyboard.press('Escape'); await p.waitForTimeout(200);
  check('get started: Escape while typing in a form box leaves it open', await p.isVisible('#walkBar'));
  await p.focus('#walkClose'); await p.keyboard.press('Escape'); await p.waitForTimeout(200);
  check('get started: Escape from inside the bar closes it, focus on the menu button', !(await p.isVisible('#walkBar')) && await p.evaluate(() => document.activeElement && document.activeElement.id === 'walkOpen'));
  // "I don't have one" on the group step: Skipped, also after a reload.
  await p.evaluate(() => showTab('overview')); await p.click('#walkOpen'); await p.waitForTimeout(400);
  if (await p.$('[data-walk-skip="group"]')) {
    await p.click('[data-walk-skip="group"]'); await p.waitForTimeout(200);
    await p.reload(); await p.waitForSelector('#creatorArea:not(.hidden)', { timeout: 30000 }); await p.waitForTimeout(3500);
    check('get started: "I don\'t have one" marks the group step Skipped, after a reload too', (await p.textContent('#walkList li[data-walk="group"] .ws')) === 'Skipped');
  } else console.log('SKIP get started: the group step is already done or switched off on this site');
  // 44 px controls, at 1366 and 390.
  for (const [w, h] of [[1366, 900], [390, 844]]) {
    await p.setViewportSize({ width: w, height: h }); await p.waitForTimeout(400);
    await p.evaluate(() => { showTab('overview'); });
    const small = await p.$$eval('#walkBar button, #walkCard button', (bs) => bs.filter((b) => b.getClientRects().length && b.offsetParent).map((b) => { const r = b.getBoundingClientRect(); return { id: b.id || b.textContent.trim().slice(0, 20), w: Math.round(r.width), h: Math.round(r.height) }; }).filter((r) => r.w < 44 || r.h < 44));
    check(`get started: every guide button is at least 44 x 44 px at ${w} wide`, small.length === 0, small);
  }
  // Phone: no sideways scrolling, the bar under the phone header, above the target, clear of the bottom bar.
  await p.evaluate(() => { walkShow('perks'); });
  await p.waitForTimeout(400);
  const wph = await p.evaluate(() => {
    const bar = document.getElementById('walkBar').getBoundingClientRect(), dock = document.querySelector('.dock').getBoundingClientRect(), t = document.querySelector('.walk-here').getBoundingClientRect();
    return { flat: document.documentElement.scrollWidth <= innerWidth + 1, barTop: Math.round(bar.top), barBottom: Math.round(bar.bottom), targetTop: Math.round(t.top), dockTop: Math.round(dock.top) };
  });
  check('get started at 390 x 844: no sideways scrolling, the bar under the header, above the target and the bottom bar', wph.flat && wph.barTop >= 50 && wph.barBottom <= wph.targetTop + 2 && wph.barBottom < wph.dockTop, wph);
  if (SHOTS) await p.screenshot({ path: SHOTS + '/walk-perks-390.png' });
  await p.setViewportSize({ width: 1366, height: 900 }); await p.waitForTimeout(300);
  // No auto-open, and no card, once the site has a member.
  const mem = await p.evaluate(() => {
    try { localStorage.removeItem('kaspass.walk'); } catch {}
    const was = data.totals.active; data.totals.active = 1; walkUpdate();
    const r = { card: !document.getElementById('walkCard').classList.contains('hidden'), bar: !document.getElementById('walkBar').classList.contains('hidden') };
    data.totals.active = was; walkUpdate(); return r;
  });
  check('get started: never opens by itself, and no card, when the site has a member', !mem.card && !mem.bar, mem);

  // The locked-in list (W10) and the launch form's words (W9, W11, W20).
  await p.evaluate(() => showTab('levels')); await p.click('#lvAdd'); await p.waitForTimeout(600);
  const form = await p.evaluate(() => ({
    period: [document.getElementById('lPeriod').value, document.getElementById('lPeriodU').value], trial: document.getElementById('lTrialU').value,
    quick: !document.getElementById('lQuickBox').classList.contains('hidden'),
    old: document.body.innerHTML.includes('These can all be changed later'),
    backup: document.getElementById('recSetup').textContent.includes("can't be swapped later"),
    ph: document.getElementById('recRecovery').placeholder,
    rows: document.getElementById('lockList').textContent,
  }));
  check('launch form: starts at 1 month and no free trial on the test network too (W20)', form.period[0] === '1' && form.period[1] === '43200' && form.trial === '0', form);
  check('launch form: the test network has the quick-test button', form.quick, form);
  check('launch form: "These can all be changed later" is gone (W9)', !form.old);
  check('payouts: the backup wallet says it can\'t be swapped later, with a kaspatest: placeholder here (W11)', form.backup && form.ph.startsWith('kaspatest:'), form);
  check('locked-in list: drawn with the period, currency and fee', /Members pay every\s*1 month/.test(form.rows) && /Priced in/.test(form.rows) && /KasPass fee/.test(form.rows), form.rows);
  await p.click('#lAdv summary'); await p.click('#lMorePrices summary');
  await p.click('#lQuick'); await p.uncheck('#lResell'); await p.fill('#lSupply', '100'); await p.fill('#lV5Life', '500'); await p.fill('#lAmount', '10'); await p.waitForTimeout(200);
  const lk = await p.evaluate(() => ({ rows: document.getElementById('lockList').textContent, warn: document.getElementById('lockWarn').textContent, warnOn: !document.getElementById('lockWarn').classList.contains('hidden') }));
  check('locked-in list: follows the form (period, resale, limit, lifetime) and warns about a test length', /10 minutes/.test(lk.rows) && /Selling or giving away\s*not allowed/.test(lk.rows) && /at most, and it can never be raised/.test(lk.rows) && /Lifetime price\s*offered/.test(lk.rows) && lk.warnOn && /test length/.test(lk.warn), lk);
  if (SHOTS) { await p.locator('#lockBox').scrollIntoViewIfNeeded(); await p.screenshot({ path: SHOTS + '/lockbox.png' }); }
  let prepares = 0; const onReq = (r) => { if (r.url().includes('/v1/launch/prepare')) prepares++; }; p.on('request', onReq);
  await p.evaluate(() => { window.kpCalls = []; });
  await p.click('#lGo'); await p.waitForTimeout(700);
  const first = await p.evaluate(() => ({ text: document.getElementById('lGo').textContent, calls: (window.kpCalls || []).filter((m) => m !== 'getAccounts') }));
  check('create: the first press sends nothing and asks for a second (W10)', prepares === 0 && first.calls.length === 0 && first.text === "Press again: these can't be changed later", { prepares, ...first });
  await p.fill('#lSupply', '50'); await p.waitForTimeout(100);
  check('create: changing the form takes the second press back', (await p.textContent('#lGo')) !== "Press again: these can't be changed later");
  p.off('request', onReq);
  // Stream mode: amounts in the list are hidden, the rest of the list and the guide stay readable.
  await p.click('label:has(#streamSw)'); await p.waitForTimeout(500);
  const sl = await p.evaluate(() => ({
    hidden: [...document.querySelectorAll('#lockBox .kp-priv')].every((e) => getComputedStyle(e).color === 'rgba(0, 0, 0, 0)'),
    n: document.querySelectorAll('#lockBox .kp-priv').length,
    barred: document.querySelectorAll('#lockBox .sx, #walkBar .sx, #walkCard .sx').length,
  }));
  check('stream mode: the locked-in list hides its amounts and bars none of its words', sl.hidden && sl.n >= 2 && sl.barred === 0, sl);
  await p.evaluate(() => document.getElementById('walkOpen').click());
  for (const id of wk.ids) {
    if (['plan', 'sale', 'payouts'].includes(id)) continue;
    await p.evaluate((id) => walkShow(id), id); await p.waitForTimeout(500);
    await p.evaluate(() => document.activeElement && document.activeElement.blur());
    const l = await p.evaluate(leaks);
    check(`stream mode: nothing private readable with the guide on "${id}"`, l.length === 0, l);
  }
  check('stream mode: the guide\'s own words stay readable ("Step N of 8")', /Step \d of \d|All done/.test(await p.textContent('#walkBar')) && await p.evaluate(() => !document.querySelector('#walkBar .sx')));
  if (SHOTS) await p.screenshot({ path: SHOTS + '/walk-stream-1366.png' });
  await p.click('#walkClose');
  // Stream mode back off the way a person would (two presses), and the form tidied.
  await p.click('#kpStream button'); await p.waitForTimeout(1000); await p.click('#kpStream button'); await p.waitForTimeout(300);
  await p.reload(); await p.waitForSelector('#creatorArea:not(.hidden)', { timeout: 30000 }); await p.waitForTimeout(3500);
  await p.evaluate(() => showTab('overview'));

  // Update 102 (RH101 R15): after topping up the fees wallet, step 7 ticks by itself when the
  // creator comes back to the tab, with no reload. The server's answer is stubbed with a topped-up
  // balance (the simulator's fees wallet may hold anything).
  const hasK = await p.evaluate(() => !!(data && data.v4 && data.v4.keeper));
  if (hasK) {
    await p.evaluate(() => { data.v4.keeper.balance_sompi = 0; renderV4(); walkUpdate(); });
    const k0 = await p.evaluate(() => document.querySelector('#walkList li[data-walk="keeper"] .ws').textContent);
    const topUp = async (route) => { const r = await route.fetch(); const j = await r.json(); if (j.v4 && j.v4.keeper) j.v4.keeper.balance_sompi = 2e8; await route.fulfill({ status: r.status(), contentType: 'application/json', body: JSON.stringify(j) }); };
    await p.route(/\/v1\/creator(\?|$)/, topUp);
    await p.evaluate(() => window.dispatchEvent(new Event('focus'))); await p.waitForTimeout(2000);
    const k1 = await p.evaluate(() => ({ ws: document.querySelector('#walkList li[data-walk="keeper"] .ws').textContent, bal: data.v4.keeper.balance_sompi }));
    await p.unroute(/\/v1\/creator(\?|$)/, topUp);
    check('fees wallet: coming back to the tab re-reads its balance and ticks step 7, no reload (102, R15)', k0 === 'To do' && k1.ws === 'Done' && k1.bal === 2e8, { k0, ...k1 });
    const bar7 = await p.evaluate(() => ({ t: window.walkBarText('keeper'), net: card.network }));
    check('get started: the fees wallet bar uses the network\'s word for KAS (102, R14)', bar7.net !== 'mainnet' && /2 test KAS/.test(bar7.t), bar7);
    await p.reload(); await p.waitForSelector('#creatorArea:not(.hidden)', { timeout: 30000 }); await p.waitForTimeout(3500);
    await p.evaluate(() => showTab('overview'));
  } else check('fees wallet: the simulated site has a fees wallet for the step 7 check', false);


  // ---- Update 105: Members and Activity tell your gifts from sales; the chain banner ----
  {
    await p.evaluate(() => showTab('members')); await p.waitForTimeout(800);
    await p.evaluate(() => localStorage.removeItem('kaspass.sort.members'));
    const heads = await p.evaluate(() => { render(); return [...document.querySelectorAll('#members th')].map((t) => ({ t: t.textContent.replace(/[▴▾▲▼]/g, '').trim(), sort: t.getAttribute('aria-sort'), btn: !!t.querySelector('button.sortbtn') })); });
    check('members (105): every sortable header is a button with aria-sort; newest first by Started', heads.filter((h) => h.btn).length >= 4 && heads.every((h) => !h.btn || h.sort) && heads.some((h) => h.t === 'Started' && h.sort === 'descending'), heads);
    const fx105 = await p.evaluate(() => {
      const now = Date.now(), d = 86400000, hx = (c) => c.repeat(64 / c.length);
      const ME = 'kaspatest:qq789twmfl0sntu57ry56llf9gux5lnse79pmpv3vwrtkff4c7cmzy2gvg8je';
      const P = (h, kind, start, extra) => ({ owner_hash: hx(h), owner_address: null, active: true, expiry_ms: chainNow() + 20 * d, kind: 'monthly', paid_sompi: 100e8, balance_sompi: 0, rate_sompi: 1, lifetime: false, bought_by: null, txid: hx('9' + h + '0'), purchase_txid: hx('8' + h + '0'), start_ms: now - start * d, payer_kind: kind, payer: null, ...extra });
      window.__saved105 = { passes: data.passes, events: data.events, free: data.free_txids, all: ALL };
      data.passes = [P('a1', 'gift_from_you', 5, { payer: ME }), P('b2', 'member', 1, { payer: ME.replace('qq789', 'qq788') }), P('c3', 'own_test', 3, { payer: ME, owner_address: ME, lifetime: true }), P('d4', 'free_month', 2)];
      data.free_txids = { [hx('8d40')]: 'promotion' };
      data.events = [
        { txid: hx('8a10'), kind: 'monthly', owner_hash: hx('a1'), amount_sompi: 100e8, fee_sompi: 0, creator_sompi: 100e8, time_ms: now - 5 * d, payer: ME, payer_kind: 'gift_from_you' },
        { txid: hx('8c30'), kind: 'monthly', owner_hash: hx('c3'), amount_sompi: 100e8, fee_sompi: 0, creator_sompi: 100e8, time_ms: now - 3 * d, payer: ME, payer_kind: 'own_test' },
        { txid: hx('8b20'), kind: 'monthly', owner_hash: hx('b2'), amount_sompi: 100e8, fee_sompi: 0, creator_sompi: 100e8, time_ms: now - 1 * d, payer: ME, payer_kind: 'member' },
        { txid: hx('8d40'), kind: 'monthly', owner_hash: hx('d4'), amount_sompi: 1e8, fee_sompi: 0, creator_sompi: 1e8, time_ms: now - 2 * d, payer_kind: 'free_month' },
      ];
      ALL = null; MEM_ALL = false; render();
      const rows = [...document.querySelectorAll('#members tr:has(td .mnote)')].map((r) => { const st = r.querySelector('td[data-l="Started"]'); return { by: r.querySelector('td[data-l="Paid by"]').textContent, start: st.firstElementChild.textContent, ends: st.querySelector('.sub').textContent, paid: r.querySelector('td[data-l="Paid"]').textContent }; });
      const heads = [...document.querySelectorAll('#members th')].map((t) => t.textContent.replace(/[▴▾▲▼]/g, '').trim());
      return { rows, heads };
    });
    check('members (106): five columns with one plan: Member, Paid by, Started, Paid and the explorer', JSON.stringify(fx105.heads) === JSON.stringify(['Member', 'Paid by', 'Started', 'Paid', 'Explorer']), fx105.heads);
    check('members (106): gifts and test buys say "your own KAS" under what was paid', fx105.rows.filter((r) => /your own KAS/.test(r.paid)).length === 2, fx105.rows);
    const by = fx105.rows.map((r) => r.by);
    check('members (105): the labels from who paid: Paid by member, Free month (promotion), Your own test buy, Given by you, newest first', /^Paid by member/.test(by[0]) && /^Free month \(promotion\)/.test(by[1]) && /^Your own test buy/.test(by[2]) && /^Given by you/.test(by[3]), fx105);
    check('members (105): start and end dates as "Dec 3, 2026", "Lifetime" for a lifetime pass', fx105.rows.every((r) => /^[A-Z][a-z]{2} \d{1,2}, \d{4}$/.test(r.start)) && fx105.rows.some((r) => r.ends === 'Lifetime') && fx105.rows.some((r) => /^to [A-Z][a-z]{2} \d{1,2}, \d{4} · \d+ \w+ left$/.test(r.ends)), fx105.rows);
    // ---- Update 106: the redesign (the owner, Dec 3): plain headers, columns that fit, a small explorer icon.
    const look = await p.evaluate(() => {
      const plain = (b) => { const c = getComputedStyle(b); return { bw: c.borderTopWidth, bg: c.backgroundColor, sh: c.boxShadow, r: c.borderTopLeftRadius, pad: c.paddingLeft, minh: c.minHeight }; };
      const hs = [...document.querySelectorAll('#members button.sortbtn, #activity button.sortbtn')].map(plain);
      const tx = document.querySelector('#members .txview');
      const who = document.querySelector('#members .whois');
      return { hs, tx: tx && { tag: tx.tagName, href: tx.getAttribute('href'), title: tx.getAttribute('title'), label: tx.getAttribute('aria-label'), icon: !!tx.querySelector('svg'), text: tx.textContent.trim(), ...plain(tx) }, who: who && { cls: who.className, ...plain(who) } };
    });
    check('members and activity (106): no header has a border, background, glow, rounding or padding', look.hs.length >= 8 && look.hs.every((h) => h.bw === '0px' && h.bg === 'rgba(0, 0, 0, 0)' && h.sh === 'none' && h.r === '0px' && h.pad === '0px'), look.hs.slice(0, 3));
    check('members (106): the explorer is a small icon button: no words, no address on hover, a label for screen readers', look.tx && look.tx.tag === 'BUTTON' && !look.tx.href && !look.tx.title && /explorer/i.test(look.tx.label || '') && look.tx.icon && !look.tx.text && look.tx.sh === 'none', look.tx);
    check('members (106): "Who is this?" is a small text link, not a pill', look.who && /linkish/.test(look.who.cls) && look.who.sh === 'none' && look.who.bg === 'rgba(0, 0, 0, 0)' && look.who.bw === '0px', look.who);
    const stale = await p.evaluate(() => { localStorage.setItem('kaspass.sort.members', JSON.stringify({ key: 'status', dir: 'asc' })); render(); const th = document.querySelector('#members button.sortbtn[data-key="start"]').parentElement.getAttribute('aria-sort'); localStorage.removeItem('kaspass.sort.members'); render(); return th; });
    check('members (106): a sort remembered on a column that went away falls back to Started, newest first', stale === 'descending', stale);
    // All plans: a Plan column, the creator's name dropped from plan names when every plan has it.
    const fits = async (w) => {
      await p.setViewportSize({ width: w, height: 900 }); await p.waitForTimeout(250);
      return p.evaluate(() => ['members', 'activity'].map((id) => {
        const t = document.getElementById(id), wrap = t.closest('.tablewrap'), panel = t.closest('.panel');
        const pr = panel.getBoundingClientRect(), tr = t.getBoundingClientRect();
        return { id, cols: t.querySelectorAll('tr.sorthead th').length, right: Math.round(tr.right), panelRight: Math.round(pr.right), scroll: wrap.scrollWidth - wrap.clientWidth };
      }));
    };
    const allFx = await p.evaluate(() => {
      window.__saved106 = { name: data.creator_name, levels: data.levels, mem: MEM_ALL };
      data.creator_name = 'Test Creator';
      if (!data.levels || data.levels.length < 2) data.levels = [{ name: 'a' }, { name: 'b' }];
      ALL = { passes: data.passes.map((x, i) => ({ ...x, plan: i % 2 ? 'Test Creator, 1 year' : 'Test Creator, 1 month', v4: true })), events: data.events.map((e, i) => ({ ...e, plan: i % 2 ? 'Test Creator, 1 year' : 'Test Creator, 1 month' })), totals: data.totals };
      MEM_ALL = true; render();
      const heads = [...document.querySelectorAll('#members tr.sorthead th')].map((t) => t.textContent.replace(/[▴▾]/g, '').trim());
      const plans = [...document.querySelectorAll('#members td[data-l="Plan"]')].map((t) => t.textContent);
      return { heads, plans };
    });
    check('members (106): six columns with All plans, the Plan column second', JSON.stringify(allFx.heads) === JSON.stringify(['Member', 'Plan', 'Paid by', 'Started', 'Paid', 'Explorer']), allFx.heads);
    check('members (106): plan names without the creator\'s name in front when every plan has it', allFx.plans.length && allFx.plans.every((t) => /^1 (month|year)/.test(t)), allFx.plans);
    const at1280 = await fits(1280), at1366 = await fits(1366);
    if (SHOTS) { await p.setViewportSize({ width: 1280, height: 900 }); await p.screenshot({ path: `${SHOTS}/members-106-1280.png`, fullPage: true }); await p.setViewportSize({ width: 1366, height: 900 }); }
    check('members and activity (106): the tables fit inside their panels at 1280 px (nothing cut off, no sideways scroll)', at1280.every((x) => x.right <= x.panelRight && x.scroll <= 1) && at1280[1].cols === 6, at1280);
    check('members and activity (106): and at 1366 px', at1366.every((x) => x.right <= x.panelRight && x.scroll <= 1), at1366);
    await p.evaluate(() => { const s = window.__saved106; data.creator_name = s.name; data.levels = s.levels; MEM_ALL = s.mem; ALL = null; render(); });
    const filt = async (sel, v, table) => { await p.selectOption(sel, v); await p.waitForTimeout(150); return p.evaluate((t) => [...document.querySelectorAll(`#${t} tr`)].slice(1).map((r) => r.textContent), table); };
    const given = await filt('#memFilter', 'given', 'members'), own = await filt('#memFilter', 'own', 'members'), freeM = await filt('#memFilter', 'free', 'members');
    check('members (105): the filter shows only what it names', given.length === 1 && /Given by you/.test(given[0]) && own.length === 1 && /Your own test buy/.test(own[0]) && freeM.length === 1 && /Free month/.test(freeM[0]), { given, own, freeM });
    await p.selectOption('#memFilter', 'all');
    await p.click('#members button.sortbtn[data-key="paid"]'); await p.waitForTimeout(150);
    const s1 = await p.evaluate(() => ({ sort: document.querySelector('#members button.sortbtn[data-key="paid"]').parentElement.getAttribute('aria-sort'), focus: document.activeElement && document.activeElement.dataset.key }));
    await p.keyboard.press('Enter'); await p.waitForTimeout(150);
    const s2 = await p.evaluate(() => ({ sort: document.querySelector('#members button.sortbtn[data-key="paid"]').parentElement.getAttribute('aria-sort'), saved: localStorage.getItem('kaspass.sort.members') }));
    check('members (105): a header sorts, again reverses (from the keyboard too), and the browser remembers it', s1.sort === 'descending' && s1.focus === 'paid' && s2.sort === 'ascending' && JSON.parse(s2.saved).key === 'paid', { s1, s2 });
    await p.evaluate(() => localStorage.removeItem('kaspass.sort.members'));
    const act = await p.evaluate(() => { render(); return [...document.querySelectorAll('#activity tr')].slice(1).map((r) => r.textContent); });
    check('activity (105): your gifts and test buys aren\'t sales, and say they\'re your own KAS', act.some((t) => /Gift from you/.test(t) && /your own KAS, not income/.test(t)) && act.some((t) => /Your own test buy/.test(t)) && act.some((t) => /Free month \(promotion\)/.test(t)) && act.filter((t) => /Sale/.test(t)).length === 1, act);
    const af = await filt('#actFilter', 'member', 'activity');
    check('activity (105): the filter (Paid by members) leaves only real sales', af.length === 1 && /Sale/.test(af[0]), af);
    await p.selectOption('#actFilter', 'all');
    const opened = await p.evaluate(() => { render(); const was = window.open; let u = null; window.open = (x) => { u = x; }; document.querySelector('#activity .txview').click(); window.open = was; return u; });
    check('activity (105): each payment links to its transaction in the explorer', /^https:\/\/explorer(-tn10)?\.kaspa\.org\/txs\/[0-9a-f]{64}$/.test(opened || ''), opened);
    // "Who is this?": only a matching wallet is kept (the server checks; stubbed here).
    await ctx.route(/\/v1\/creator\/member-wallet(\?|$)/, (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, owner_address: 'kaspatest:qq789twmfl0sntu57ry56llf9gux5lnse79pmpv3vwrtkff4c7cmzy2gvg8je' }) }));
    await p.click('#members .whois >> nth=0');
    await p.fill('#members .whobox:not(.hidden) input', 'kaspatest:qq789twmfl0sntu57ry56llf9gux5lnse79pmpv3vwrtkff4c7cmzy2gvg8je');
    await p.click('#members .whobox:not(.hidden) .whogo'); await p.waitForTimeout(400);
    check('members (105): "Who is this?" fills in the member\'s wallet once the server confirms it', (await p.evaluate(() => data.passes.filter((x) => x.owner_address).length)) >= 2);
    await ctx.unroute(/\/v1\/creator\/member-wallet(\?|$)/);
    await p.evaluate(() => { const s = window.__saved105; data.passes = s.passes; data.events = s.events; data.free_txids = s.free; ALL = s.all; render(); });
    // Settings › Your own wallets, against the real server.
    await p.evaluate(() => showTab('settings')); await p.waitForTimeout(800);
    const owl = await p.evaluate(async () => ({ list: document.querySelector('#ownList').textContent, me: (await (await fetch('/v1/tier')).json()).creator_address }));
    check('settings (105): Your own wallets starts with the creator wallet', owl.list.includes(owl.me) && /creator wallet/.test(owl.list), owl);
    await p.fill('#ownAdd', 'not a wallet'); await p.click('#ownAddGo'); await p.waitForTimeout(800);
    const bad105 = await p.textContent('#ownList');
    await p.fill('#ownAdd', 'kaspatest:qq789twmfl0sntu57ry56llf9gux5lnse79pmpv3vwrtkff4c7cmzy2gvg8je'); await p.click('#ownAddGo'); await p.waitForTimeout(1200);
    const added = await p.textContent('#ownList');
    check('settings (105): a wallet on this network can be added; something else is refused', !bad105.includes('not a wallet') && added.includes('qq789twmfl0s') && /added by you/.test(added), { bad105, added });
    await p.click('#ownList .ownRemove'); await p.waitForTimeout(1200);
    check('settings (105): and removed again', !(await p.textContent('#ownList')).includes('qq789twmfl0s'));
    // The chain banner (from /v1/health), and skipping ahead only on the second press.
    let skips = 0;
    await ctx.route(/\/v1\/health(\?|$)/, (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, synced: true, error: 'behind_node_history', behind_since_ms: Date.now() - 9e7, last_read_s_ago: 90000 }) }));
    await ctx.route(/\/v1\/creator\/skip-ahead(\?|$)/, (r) => { skips++; r.fulfill({ status: 200, contentType: 'application/json', body: '{"ok":true}' }); });
    await p.evaluate(() => loadChain()); await p.waitForTimeout(400);
    const ban = await p.evaluate(() => ({ on: !document.querySelector('#chainBanner').classList.contains('hidden'), t: document.querySelector('#chainTitle').textContent, skip: !document.querySelector('#chainSkipBox').classList.contains('hidden') }));
    check('chain (105): behind the network, the dashboard says so and offers to skip ahead', ban.on && ban.skip && /fell too far behind the network to catch up/.test(ban.t), ban);
    await p.click('#chainSkip'); await p.waitForTimeout(300);
    const first = { skips, t: await p.textContent('#chainSkip') };
    await p.click('#chainSkip'); await p.waitForTimeout(500);
    check('chain (105): skipping ahead takes two presses', first.skips === 0 && /Press again/.test(first.t) && skips === 1, { first, skips });
    // Update 107: mainnet's banner keeps the oldest kept block; a test network's says the newest block, and
    // the done message follows the server's to_kind.
    await p.waitForTimeout(300);
    const main107 = await p.evaluate(() => ({ main: !document.querySelector('#chainSkipMain').classList.contains('hidden'), test: !document.querySelector('#chainSkipTest').classList.contains('hidden'), msg: document.querySelector('#chainSkipMsg').textContent }));
    check('chain (107): without a test network the banner and the done message say the oldest kept block', main107.main && !main107.test && /oldest kept block/.test(main107.msg), main107);
    await ctx.unroute(/\/v1\/health(\?|$)/); await ctx.unroute(/\/v1\/creator\/skip-ahead(\?|$)/);
    await ctx.route(/\/v1\/health(\?|$)/, (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, synced: true, network: 'testnet-10', error: 'behind_node_history', behind_since_ms: Date.now() - 9e7, last_read_s_ago: 90000 }) }));
    await ctx.route(/\/v1\/creator\/skip-ahead(\?|$)/, (r) => { skips++; r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, to: 'ab'.repeat(32), to_kind: 'tip' }) }); });
    await p.evaluate(() => loadChain()); await p.waitForTimeout(400);
    const test107 = await p.evaluate(() => ({ main: !document.querySelector('#chainSkipMain').classList.contains('hidden'), test: !document.querySelector('#chainSkipTest').classList.contains('hidden'), t: document.querySelector('#chainSkipTest').textContent }));
    check('chain (107): on a test network the banner says Skip ahead goes to the newest block', !test107.main && test107.test && /newest block/.test(test107.t) && /Nothing on a test network matters/.test(test107.t), test107);
    await p.click('#chainSkip'); await p.waitForTimeout(300); await p.click('#chainSkip'); await p.waitForTimeout(600);
    const done107 = { skips, msg: await p.textContent('#chainSkipMsg') };
    check('chain (107): on a test network, still two presses, and done says the newest block', skips === 2 && /newest block/.test(done107.msg), done107);
    await ctx.unroute(/\/v1\/health(\?|$)/);
    await ctx.route(/\/v1\/health(\?|$)/, (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, synced: true, error: null, behind_since_ms: null, last_read_s_ago: 4000 }) }));
    await p.evaluate(() => loadChain()); await p.waitForTimeout(400);
    const slow = await p.evaluate(() => ({ on: !document.querySelector('#chainBanner').classList.contains('hidden'), t: document.querySelector('#chainTitle').textContent, skip: !document.querySelector('#chainSkipBox').classList.contains('hidden') }));
    check('chain (105): an hour without a read shows a banner, with no skip button', slow.on && !slow.skip && /hasn't read the chain for 66 minutes/.test(slow.t), slow);
    // Update 109: a stuck test site (the server says can_skip) gets the Skip ahead box too, with its own words.
    await ctx.unroute(/\/v1\/health(\?|$)/);
    await ctx.route(/\/v1\/health(\?|$)/, (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, synced: false, network: 'testnet-10', error: 'node_not_answering', behind_since_ms: Date.now() - 4e5, last_read_s_ago: 200, lag_s: null, can_skip: true }) }));
    await p.evaluate(() => loadChain()); await p.waitForTimeout(400);
    const stuck = await p.evaluate(() => ({ on: !document.querySelector('#chainBanner').classList.contains('hidden'), t: document.querySelector('#chainTitle').textContent, x: document.querySelector('#chainText').textContent, skip: !document.querySelector('#chainSkipBox').classList.contains('hidden'), test: !document.querySelector('#chainSkipTest').classList.contains('hidden') }));
    check('chain (109): a stuck test site says so and offers Skip ahead', stuck.on && stuck.skip && stuck.test && /can't keep up with the test network/.test(stuck.t) && /aren't answering in time/.test(stuck.x), stuck);
    await ctx.unroute(/\/v1\/health(\?|$)/);
    await ctx.route(/\/v1\/health(\?|$)/, (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, synced: true, network: 'testnet-10', error: null, behind_since_ms: null, last_read_s_ago: 2, lag_s: 1500, can_skip: true }) }));
    await p.evaluate(() => loadChain()); await p.waitForTimeout(400);
    const lagging = await p.evaluate(() => ({ x: document.querySelector('#chainText').textContent, skip: !document.querySelector('#chainSkipBox').classList.contains('hidden') }));
    check('chain (109): a test site that reads but is far behind says how far, and offers Skip ahead', lagging.skip && /about 25 minutes behind/.test(lagging.x), lagging);
    await ctx.unroute(/\/v1\/health(\?|$)/);
    await ctx.route(/\/v1\/health(\?|$)/, (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, synced: false, network: 'mainnet', error: 'node_not_answering', behind_since_ms: Date.now() - 4e5, last_read_s_ago: 200, lag_s: null, can_skip: false }) }));
    await p.evaluate(() => loadChain()); await p.waitForTimeout(400);
    check('chain (109): on mainnet the same trouble offers no Skip ahead', await p.evaluate(() => document.querySelector('#chainSkipBox').classList.contains('hidden')));
    await ctx.unroute(/\/v1\/health(\?|$)/); await ctx.unroute(/\/v1\/creator\/skip-ahead(\?|$)/);
    await p.evaluate(() => loadChain()); await p.waitForTimeout(400);
    check('chain (105): no banner on a healthy site', await p.evaluate(() => document.querySelector('#chainBanner').classList.contains('hidden')));
    const h105 = await p.evaluate(async () => await (await fetch('/v1/health')).json());
    check('/v1/health (105): has error and behind_since_ms (null when reading fine)', 'error' in h105 && 'behind_since_ms' in h105 && h105.error === null, h105);
    check('/v1/health (109): has lag_s and can_skip, and a site that reads fine can\'t skip', 'lag_s' in h105 && h105.can_skip === false && (h105.lag_s === null || h105.lag_s < 120), h105);
    const noSkip = await p.evaluate(async () => { const s = new URLSearchParams(location.search).get('session') || (typeof session !== 'undefined' ? session : ''); const r = await fetch('/v1/creator/skip-ahead', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ session: s }) }); return { status: r.status, text: await r.text() }; });
    check('skip ahead (109): the server refuses it while the site reads fine', noSkip.status >= 400 && /nothing to skip|sign in/i.test(noSkip.text), noSkip);
    // The tax download and the partner feed carry payer_kind as a new field; `kind` stays.
    const feed = await p.evaluate(async () => {
      const csv = await (await fetch('/v1/creator/payments.csv', { headers: { 'x-kaspass-session': session } })).text();
      const evs = ALL && ALL.events && ALL.events.length ? ALL.events : data.events, ps = ALL && ALL.passes ? ALL.passes : data.passes;
      const e = evs.find((x) => x.amount_sompi > 0 && x.payer_kind);
      const who = e && (ps.find((x) => x.owner_hash === e.owner_hash) || {}).owner_address;
      const m = who ? await (await fetch('/v1/member?address=' + encodeURIComponent(who))).json() : null;
      return { head: csv.split('\n')[0], rows: csv.trim().split('\n').length - 1, kinds: evs.map((x) => x.payer_kind), member: m && (m.payments || []).map((x) => [x.kind, x.payer_kind]) };
    });
    check('payments (105): the tax download adds payer_kind as its last column; the old columns stay', feed.head === 'txid,time_utc,plan_level_id,plan_name,kind,kas_paid,cad_quoted,credit_cad,payer_kind', feed);
    if (!feed.kinds.length) console.log('SKIP payments (105): the simulated site has no payments to label');
    else check('payments (105): every payment has a payer_kind in the dashboard, and in /v1/member next to kind', feed.kinds.every((k) => ['member', 'gift_from_you', 'own_test', 'free_month', 'gift'].includes(k)) && (!feed.member || feed.member.every(([k, pk]) => k && pk)), feed);
    await p.evaluate(() => showTab('overview'));
  }

  // ---- Update 106: anonymous daily counts --------------------------------------------------
  {
    const counts = () => p.evaluate(async () => (await (await fetch('/v1/creator/counts?days=30', { headers: { 'x-kaspass-session': session } })).json()));
    const today = (c) => (c.days && c.days.length ? c.days[c.days.length - 1] : {});
    const pub0 = await p.evaluate(async () => (await fetch('/v1/counts')).status);
    check('counts (106): GET /v1/counts is off by default (404)', pub0 === 404, pub0);
    const bad = await p.evaluate(async () => [(await fetch('/v1/count', { method: 'POST', body: JSON.stringify({ event: 'wallet_address' }) })).status, (await fetch('/v1/count', { method: 'POST', body: 'x'.repeat(500) })).status]);
    check('counts (106): only the eight event names are taken', bad[0] === 400 && bad[1] >= 400, bad);
    const cross = await ctx.request.post(S + '/v1/count', { headers: { origin: 'https://other.example', 'content-type': 'text/plain' }, data: JSON.stringify({ event: 'page_opens' }) });
    check('counts (106): a beacon from another website is refused', cross.status() === 403, cross.status());
    // The membership page reports page opens, plan presses, sign-ins and payments by beacon.
    const c0 = await counts();
    const m = await ctx.newPage();
    const beacons = [];
    m.on('request', (r) => { if (r.url().endsWith('/v1/count')) { try { beacons.push(JSON.parse(r.postData() || '{}').event); } catch {} } });
    await m.goto(S + '/'); await m.waitForTimeout(2500);
    check('counts (106): opening the membership page sends one "page_opens" beacon, and nothing else about the visitor', beacons.filter((e) => e === 'page_opens').length === 1 && beacons.length === 1, beacons);
    const choose = m.locator('#levelsBox button:visible').first();
    if (await choose.count()) { await choose.click(); await m.waitForTimeout(800); }
    check('counts (106): pressing a plan\'s button sends "plan_presses"', beacons.includes('plan_presses'), beacons);
    if (await m.isVisible('#signin')) { await m.click('#signin'); await m.waitForTimeout(4000); }
    check('counts (106): signing in sends "signins"', beacons.includes('signins'), beacons);
    if (await m.isVisible('#payGo')) {
      await m.click('#payGo'); await m.waitForTimeout(5000);
      check('counts (106): a payment that fails sends "pay_started" then "pay_failed"', beacons.includes('pay_started') && beacons.includes('pay_failed') && !beacons.includes('pay_finished'), beacons);
      await m.evaluate(() => { const r = window.kaspire.request; window.kaspire.request = async (a) => { if (a.method === 'signPskt') throw Object.assign(new Error('Cancelled.'), { code: 4001 }); return r(a); }; });
      if (await m.isEnabled('#payGo')) { await m.click('#payGo'); await m.waitForTimeout(5000); }
      check('counts (106): one cancelled in Kaspire sends "pay_cancelled"', beacons.includes('pay_cancelled'), beacons);
    } else console.log('SKIP counts (106): no pay button for the simulated creator on its own page (already a member); payment beacons not checked here');
    await m.close();
    const c1 = await counts();
    check('counts (106): the page open shows in the creator\'s counts', (today(c1).page_opens || 0) >= (today(c0).page_opens || 0) + 1 && (today(c1).signins || 0) >= (today(c0).signins || 0) + 1, [today(c0), today(c1)]);
    // One visitor counts once a day per event (an in-memory set of hashes; nothing saved about them).
    const dd = await p.evaluate(async () => {
      const send = (ip) => fetch('/v1/count', { method: 'POST', headers: { 'x-forwarded-for': ip }, body: JSON.stringify({ event: 'return_arrivals' }) });
      const get = async () => { const j = await (await fetch('/v1/creator/counts?days=1', { headers: { 'x-kaspass-session': session } })).json(); return j.days[j.days.length - 1].return_arrivals; };
      const a = await get(); await send('203.0.113.7'); await send('203.0.113.7'); await send('203.0.113.8'); const b = await get();
      return { a, b };
    });
    check('counts (106): the same visitor twice counts once; another visitor counts too', dd.b - dd.a === 2, dd);
    // The Overview's table, the CSV, and the Settings switch.
    await p.evaluate(async () => { showTab('overview'); await loadCounts(); }); await p.waitForTimeout(400);
    const ov = await p.evaluate(() => ({ on: !document.querySelector('#countsPanel').classList.contains('hidden'), steps: [...document.querySelectorAll('#countsFunnel tr')].slice(1).map((r) => r.firstElementChild.textContent), lead: document.querySelector('#countsLead').textContent, days: document.querySelectorAll('#countsT tr').length - 1 }));
    check('counts (106): Overview shows the last 30 days in five steps, says the numbers are approximate, and a day-by-day table', ov.on && ov.steps.join('|') === 'Opened your page|Pressed a plan|Signed in|Started paying|Finished paying' && /Approximate/.test(ov.lead) && ov.days >= 1, ov);
    const csv = await p.evaluate(async () => (await (await fetch('/v1/creator/counts.csv', { headers: { 'x-kaspass-session': session } })).text()));
    check('counts (106): the CSV has a date column and one column per event', csv.split('\n')[0] === 'date,page_opens,return_arrivals,plan_presses,signins,pay_started,pay_finished,pay_failed,pay_cancelled' && /^\d{4}-\d{2}-\d{2},\d+/m.test(csv), csv.slice(0, 200));
    await p.evaluate(() => showTab('settings')); await p.waitForTimeout(500);
    const words = await p.textContent('#countsPubPanel');
    check('counts (106): the Settings switch says exactly what becomes public, and starts off', /no wallets, no addresses, nothing about any visitor/.test(words) && !(await p.isChecked('#countsPub')), words.slice(0, 200));
    await p.click('label:has(#countsPub)'); await p.waitForTimeout(800);
    const pub = await p.evaluate(async () => { const r = await fetch('/v1/counts?days=7'); return { status: r.status, text: await r.text() }; });
    let pj = {}; try { pj = JSON.parse(pub.text); } catch {}
    const row = (pj.days || [])[(pj.days || []).length - 1] || {};
    check('counts (106): turned on, /v1/counts answers in the agreed shape (version, tz_min, zone, read_ms, counting_since, events, one row per day)', pub.status === 200 && JSON.stringify(Object.keys(pj)) === JSON.stringify(['version', 'tz_min', 'zone', 'read_ms', 'counting_since', 'events', 'days']) && pj.version === 1 && typeof pj.tz_min === 'number' && JSON.stringify(Object.keys(row)) === JSON.stringify(['date', 'page_opens', 'return_arrivals', 'plan_presses', 'signins', 'pay_started', 'pay_finished', 'pay_failed', 'pay_cancelled']), pub.text.slice(0, 400));
    check('counts (106): nothing about a visitor in it', !/203\.0\.113|kaspa(test)?:/.test(pub.text), pub.text.slice(0, 200));
    await p.click('label:has(#countsPub)'); await p.waitForTimeout(800);
    check('counts (106): turned off again, it is a 404 again', (await p.evaluate(async () => (await fetch('/v1/counts')).status)) === 404);
    await p.evaluate(() => showTab('overview'));
  }

  // ---- Stream mode ----
  await p.click('label:has(#streamSw)');
  await p.waitForTimeout(500);
  check('stream mode: the switch turns it on and the badge shows', await p.evaluate(() => document.documentElement.classList.contains('stream')) && await p.isVisible('#kpStream'));
  const tabs = await p.$$eval('#tabs button[data-tab]:not(.hidden)', (els) => els.map((e) => e.dataset.tab));
  for (const tab of tabs) {
    await p.click(`#tabs [data-tab="${tab}"]`); await p.waitForTimeout(1500);
    // Open every fold, so what's inside counts too.
    await p.$$eval(`[data-pane="${tab}"] details`, (ds) => ds.forEach((d) => (d.open = true)));
    await p.waitForTimeout(200);
    const l = await p.evaluate(leaks);
    check(`stream mode: nothing private readable on ${tab}`, l.length === 0, l);
    if (SHOTS) await p.screenshot({ path: `${SHOTS}/stream-${tab}.png`, fullPage: true });
  }
  // Again with a member, payments and promotion claims, so every list has something private in it.
  const fx = await p.evaluate(() => {
    try {
      const A = 'kaspatest:qq2u5wd0q4yfh0s4l7gj0xkq7v8m8tfx2ygz6f5yh0lcpp2nxku9wk7xglqe8';
      const T = 'ab12'.repeat(16), H = 'cd34'.repeat(16), now = Date.now();
      data.events = [{ txid: T, kind: 'monthly', owner_hash: H, amount_sompi: 25617000000, fee_sompi: 0, creator_sompi: 25617000000, time_ms: now - 86400000, payer: 'kaspatest:qq789twmfl0sntu57ry56llf9gux5lnse79pmpv3vwrtkff4c7cmzy2gvg8je', payer_kind: 'gift_from_you' }, { txid: 'ef56'.repeat(16), kind: 'monthly', owner_hash: H, amount_sompi: 100000000, fee_sompi: 0, creator_sompi: 100000000, time_ms: now - 3600000 }];
      data.free_txids = { ['ef56'.repeat(16)]: 'promotion' };
      data.passes = [{ owner_hash: H, owner_address: A, active: true, expiry_ms: now + 9e8, kind: 'monthly', paid_sompi: 25617000000, balance_sompi: 0, rate_sompi: 1, lifetime: false, bought_by: A, note: 'Alex from Telegram', txid: T, start_ms: now - 86400000, purchase_txid: T, payer: 'kaspatest:qq789twmfl0sntu57ry56llf9gux5lnse79pmpv3vwrtkff4c7cmzy2gvg8je', payer_kind: 'gift_from_you' }, { owner_hash: 'ef78'.repeat(16), owner_address: null, active: true, expiry_ms: now + 9e8, kind: 'monthly', paid_sompi: 100000000, balance_sompi: 0, rate_sompi: 1, lifetime: false, bought_by: null, txid: 'ef56'.repeat(16), start_ms: now - 3600000, purchase_txid: 'ef56'.repeat(16), payer_kind: 'free_month' }];
      data.totals = { ...data.totals, earned_sompi: 25717000000, active: 1, sales: 2 };
      memberNames[A] = { kas: '888.kas' };
      ALL = null; render();
      if (typeof PR !== 'undefined' && PR) { PR.claims = [{ at_ms: now - 3600000, wallet: A, nfts: ['mig:' + 'ef56'.repeat(16)], txid: 'ef56'.repeat(16) }]; renderPromo(); }
      return 'ok';
    } catch (e) { return e.message; }
  });
  check('stream mode: sample members, payments and claims drawn', fx === 'ok', fx);
  check('activity: a free month paid by the fees wallet is named as one', (await p.textContent('#recent')).includes('Free month (promotion)'));
  if (await p.$('#prClaims tr')) check('promotion claims: "What counted" says it in words', (await p.textContent('#prClaims')).includes('1 KAT Bridge migration'));
  for (const tab of ['overview', 'members', 'promos']) {
    await p.click(`#tabs [data-tab="${tab}"]`); await p.waitForTimeout(600);
    const l = await p.evaluate(leaks);
    check(`stream mode: nothing private readable on ${tab}, with sample data`, l.length === 0, l);
    if (SHOTS) await p.screenshot({ path: `${SHOTS}/stream-${tab}-data.png`, fullPage: true });
  }
  // Fable's findings S2, S7, S10, S15, S20 (claude/kaspass-fable-stream-mode-review-92.md).
  check('stream mode: no tooltip on the side menu wallet line', await p.evaluate(() => !document.getElementById('sideAddr').title));
  // Bars in the same text size and font are one width, whatever is under them (a bar is 7 characters wide).
  const widths = await p.$$eval('.sx', (els) => { const g = {}; for (const e of els) { if (!e.getClientRects().length || e.closest('.kp-shown')) continue; const cs = getComputedStyle(e); const k = cs.fontSize + ' ' + cs.fontFamily + ' ' + cs.fontWeight; (g[k] = g[k] || new Set()).add(Math.round(e.getBoundingClientRect().width)); } return Object.entries(g).filter(([, s]) => s.size > 1).map(([k, s]) => k + ': ' + [...s].join('/')); });
  check('stream mode: grey bars in the same text size are all one width, whatever is under them', widths.length === 0, widths);
  await p.click('#tabs [data-tab="page"]'); await p.waitForTimeout(600);
  const ed = await p.$('#pgIntroEd [contenteditable], #pgIntroEd[contenteditable]');
  if (ed && await ed.isVisible()) {
    await ed.click(); await p.keyboard.press('End');
    await p.keyboard.type(' Join by Nov 18 for $5 a month. Ask alex.kas about it');
    const txt = await ed.evaluate((e) => e.textContent);
    check('stream mode: typing in the intro editor keeps the text in order', txt.endsWith('Join by Nov 18 for $5 a month. Ask alex.kas about it'), txt.slice(-80));
    await ed.evaluate((e, t) => { e.textContent = e.textContent.replace(t, ''); }, ' Join by Nov 18 for $5 a month. Ask alex.kas about it');
  } else console.log('SKIP editor: no intro editor visible');
  // A double-click on Turn off, or on the switch, does not turn it off.
  await p.dblclick('#kpStream button'); await p.waitForTimeout(300);
  check('stream mode: a double-click on Turn off does not turn it off', await p.evaluate(() => document.documentElement.classList.contains('stream')));
  await p.waitForTimeout(5500);
  await p.dblclick('label:has(#streamSw)'); await p.waitForTimeout(300);
  check('stream mode: a double-click on the switch does not turn it off', await p.evaluate(() => document.documentElement.classList.contains('stream')));
  await p.waitForTimeout(5500);
  // A link with ?stream=0 doesn't turn it off, and the parameter leaves the address bar.
  const z = await ctx.newPage();
  await z.goto(S + '/?stream=0'); await z.waitForTimeout(1500);
  check('stream mode: a ?stream=0 link does not turn it off', await z.evaluate(() => document.documentElement.classList.contains('stream') && !location.search.includes('stream')));
  await z.close();
  // A contrast theme (forced colours) still shows only boxes.
  const fc = await b.newContext({ viewport: { width: 1366, height: 900 }, forcedColors: 'active' });
  await fc.addInitScript(() => { try { localStorage.setItem('kaspass.stream', '1'); } catch {} });
  const fp = await fc.newPage();
  await fp.goto(S + '/'); await fp.waitForTimeout(3500);
  const cover = await fp.evaluate(() => { const s = [...document.querySelectorAll('.sx, .kasn')].find((e) => e.getClientRects().length); if (!s) return 'none'; const a = getComputedStyle(s, '::after'); return a.content !== 'none' && a.position === 'absolute' ? 'covered' : 'bare'; });
  check('stream mode: in a contrast theme, hidden details are covered by a box', cover === 'covered' || cover === 'none', cover);
  if (SHOTS) await fp.screenshot({ path: SHOTS + '/stream-forced-colors.png', fullPage: true });
  await fc.close();
  // Another tab that was already open follows the switch.
  const other = await ctx.newPage();
  await p.waitForTimeout(5500);
  await p.click('#kpStream button'); await p.waitForTimeout(1000); await p.click('#kpStream button'); await p.waitForTimeout(300);
  await other.goto(S + '/'); await other.waitForTimeout(2500);
  check('stream mode: off in this tab (two presses a second apart)', await p.evaluate(() => !document.documentElement.classList.contains('stream')));
  await p.click('label:has(#streamSw)'); await p.waitForTimeout(800);
  check('stream mode: a tab that was already open turns on with the switch', await other.evaluate(() => document.documentElement.classList.contains('stream')));
  await other.close();
  // The side menu and the top too.
  check('stream mode: the signed-in wallet in the side menu is hidden', await p.evaluate(() => getComputedStyle(document.getElementById('sideAddr')).color === 'rgba(0, 0, 0, 0)'));
  // Reveal beside the fees wallet's address.
  await p.click('#tabs [data-tab="promos"]'); await p.waitForTimeout(800);
  const rev = await p.$('#v4Panel .kp-reveal');
  if (rev && await rev.isVisible()) {
    await rev.click();
    check('stream mode: Reveal shows the fees wallet address', await p.evaluate(() => getComputedStyle(document.getElementById('kAddr')).color !== 'rgba(0, 0, 0, 0)'));
    await rev.click();
    check('stream mode: Hide hides it again', await p.evaluate(() => getComputedStyle(document.getElementById('kAddr')).color === 'rgba(0, 0, 0, 0)'));
  } else console.log('SKIP reveal: no fees wallet address on this site');
  // Clicking a grey bar shows just that one.
  const bar = await p.$('.sx:visible');
  if (bar) { await bar.click(); check('stream mode: clicking a grey bar shows it', await bar.evaluate((e) => e.classList.contains('kp-shown'))); }
  // Turning off takes two presses, at least 0.8 seconds apart.
  await p.waitForTimeout(5500);
  await p.click('#kpStream button');
  check('stream mode: one press of Turn off does not turn it off', await p.evaluate(() => document.documentElement.classList.contains('stream')) && /Press again/.test(await p.textContent('#kpStream button')));
  await p.waitForTimeout(1000);
  await p.click('#kpStream button');
  check('stream mode: the second press turns it off', await p.evaluate(() => !document.documentElement.classList.contains('stream')));
  // On the membership page of the same site, from the dashboard's switch (same browser).
  await p.click('label:has(#streamSw)'); await p.waitForTimeout(300);
  const m = await ctx.newPage();
  await m.goto(S + '/'); await m.waitForTimeout(4000);
  const ml = await m.evaluate(leaks);
  check('stream mode: the membership page follows the switch and hides prices and dates', (await m.evaluate(() => document.documentElement.classList.contains('stream'))) && ml.length === 0, ml);
  if (SHOTS) await m.screenshot({ path: SHOTS + '/stream-member-page.png', fullPage: true });
  // Update 97 (UI88 M16, M17): sign-in at 360 px fits, and a phone with a Kaspire wallet in the page
  // (the Kaspire app's own browser) gets the ordinary sign-in button; a phone without one, the app.
  {
    const { devices } = require('playwright');
    const n = await b.newContext({ viewport: { width: 360, height: 640 } });
    const q = await n.newPage();
    await q.goto(S + '/dashboard'); await q.waitForTimeout(2500);
    const fit = await q.evaluate(() => { const r = [...document.querySelectorAll('#wcGo, #signin')].filter((e) => e.getClientRects().length).map((e) => Math.round(e.getBoundingClientRect().right)); return { flat: document.documentElement.scrollWidth <= innerWidth + 1, right: Math.max(0, ...r) }; });
    check('dashboard sign-in at 360 px: nothing runs off the side (97, UI88 M16)', fit.flat && fit.right <= 360, fit);
    if (SHOTS) await q.screenshot({ path: SHOTS + '/dash-signin-360.png' });
    await n.close();
    for (const wallet of [false, true]) {
      const c = await b.newContext({ ...devices['Pixel 5'] });
      if (wallet) await c.addInitScript(() => { window.kaspire = { isKaspire: true, request: async () => { throw new Error('not in this test'); } }; });
      const w = await c.newPage();
      await w.goto(S + '/dashboard'); await w.waitForTimeout(2500);
      const v = await w.evaluate(() => ({ signin: !document.getElementById('signin').classList.contains('hidden'), app: document.getElementById('wcGo').textContent }));
      check(wallet ? 'dashboard on a phone with a Kaspire wallet in the page: the ordinary sign-in button (97, UI88 M17)' : 'dashboard on a phone without a wallet in the page: the Kaspire app is the way in', wallet ? v.signin : !v.signin && /Kaspire app/.test(v.app), v);
      await c.close();
    }
  }
  check('dashboard: no script errors', errs.length === 0, errs);
  await b.close();
  console.log(ok ? 'DASHBOARD OK' : 'DASHBOARD FAILED');
  process.exit(ok ? 0 : 1);
})().catch((e) => { console.log('FAIL dashboard test crashed: ' + e.message); process.exit(1); });
