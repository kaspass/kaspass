// A test site that is really stuck (update 110), not a stubbed banner: the simulator's node
// stops answering pages (KASPASS_SIM_HANG names a file; while it exists every page hangs and the
// reader gives up after 60 seconds, holding the node connection all that time, as on a live site).
// Then, signed in as the creator in a real browser: the dashboard offers Skip ahead after three
// minutes without a page, two presses approve it, a second request gets the same answer, and once
// pages answer again the site reads from the newest block.
//
// It takes about seven minutes, so it is not part of dev/check.sh. Run it with dev/stuck.sh, or:
//   node dev/stuck.js http://127.0.0.1:8790 /tmp/kaspass-sim-hang
// against a simulator started with KASPASS_SIM_HANG=/tmp/kaspass-sim-hang.
//
// What it proves that 109's stubbed checks could not: on 109, Skip ahead opened only once a plan
// carried the node_not_answering label (three failed reads) and three more minutes had passed
// since the first failure: four minutes here, and never on a site whose plans stand at different
// spots, because the watchdog restarts it first. 110 opens it three minutes after the last page.
const fs = require('fs');
const { chromium } = require('playwright');
const req2 = (a, b) => { try { return require(a); } catch { return require(b); } };
const { schnorr } = req2('@noble/curves/secp256k1.js', '@noble/curves/secp256k1');
const { blake2b } = req2('@noble/hashes/blake2.js', '@noble/hashes/blake2b');
const S = (process.argv[2] || 'http://127.0.0.1:8790').replace('127.0.0.1', 'localhost');
const HANG = process.argv[3] || '/tmp/kaspass-sim-hang';
let ok = true;
const check = (name, cond, extra) => { ok = ok && !!cond; console.log((cond ? 'PASS ' : 'FAIL ') + name + (!cond && extra !== undefined ? '   ' + JSON.stringify(extra).slice(0, 600) : '')); };
const KEY = new Uint8Array(32).fill(0x11);
const sign = (message) => {
  const h = blake2b(new TextEncoder().encode(message), { dkLen: 32, key: new TextEncoder().encode('PersonalMessageSigningHash') });
  return Buffer.from(schnorr.sign(h, KEY)).toString('hex');
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  try { fs.unlinkSync(HANG); } catch {}
  const b = await chromium.launch(process.env.KASPASS_CHROME ? { executablePath: process.env.KASPASS_CHROME } : {});
  const ctx = await b.newContext({ viewport: { width: 1366, height: 900 } });
  await ctx.exposeBinding('kpSign', (_src, message) => sign(message));
  await ctx.addInitScript(() => {
    const me = async () => (await (await fetch('/v1/tier')).json()).creator_address;
    window.kaspire = {
      isKaspire: true,
      request: async ({ method, params }) => {
        if (method === 'getAccounts' || method === 'requestAccounts') return [await me()];
        if (method === 'signMessage') return { signature: await window.kpSign(params.message) };
        throw new Error('not in this test: ' + method);
      },
    };
  });
  const p = await ctx.newPage();
  const errs = []; p.on('pageerror', (e) => errs.push(e.message));
  await p.goto(S + '/v1/health');
  const health = () => p.evaluate(async () => await (await fetch('/v1/health?x=' + Date.now())).json());
  const banner = () => p.evaluate(() => ({
    on: !document.querySelector('#chainBanner').classList.contains('hidden'),
    skip: !document.querySelector('#chainSkipBox').classList.contains('hidden'),
    t: document.querySelector('#chainTitle').textContent, x: document.querySelector('#chainText').textContent,
  }));

  // Before: a site that reads fine.
  let h = await health();
  for (let i = 0; i < 30 && !h.synced; i++) { await sleep(2000); h = await health(); }
  check('before: the site reads the chain and Skip ahead is closed', h.synced && h.error === null && h.can_skip === false && h.last_read_s_ago < 30 && h.network !== 'mainnet', h);
  await p.goto(S + '/dashboard');
  await p.click('#signin');
  await p.waitForSelector('#creatorArea:not(.hidden)', { timeout: 30000 });
  await p.waitForTimeout(3000);
  check('before: signed in as the creator, no banner', !(await banner()).on, await banner());

  // The node stops answering pages.
  fs.writeFileSync(HANG, 'hang\n');
  const t0 = Date.now();
  const seen = [];
  let opened = null;
  while (Date.now() - t0 < 300000) {
    h = await health();
    const s = Math.round((Date.now() - t0) / 1000);
    seen.push([s, h.error, h.can_skip, h.last_read_s_ago]);
    if (h.can_skip) { opened = s; break; }
    await sleep(5000);
  }
  const early = seen.filter(([s, , can]) => s < 165 && can);
  check('stuck: Skip ahead stays closed for the first minutes', early.length === 0, early);
  // 109 opened it after four minutes here (the label, then three minutes from the first failure).
  check('stuck: Skip ahead opens three minutes after the last page (109: four, or never)', opened !== null && opened >= 165 && opened <= 205, { opened, seen: seen.slice(-6) });
  check('stuck: /v1/health says node_not_answering, since about the last page', h.error === 'node_not_answering' && h.behind_since_ms && Math.abs(h.behind_since_ms - t0) < 70000 && h.lag_s !== undefined, h);
  console.log('     opened after ' + opened + ' s; readings (s, error, can_skip, last_read_s_ago): ' + JSON.stringify(seen.filter((_, i) => i % 6 === 0 || i === seen.length - 1)));

  // The dashboard says so and offers Skip ahead.
  await p.evaluate(() => loadChain()); await p.waitForTimeout(1500);
  let bn = await banner();
  check('stuck: the dashboard says the test site can\'t keep up, and offers Skip ahead', bn.on && bn.skip && /can't keep up with the test network/.test(bn.t) && /aren't answering in time/.test(bn.x), bn);

  // Two presses. The node connection is held by the page that hangs, so this can take a minute.
  await p.click('#chainSkip'); await p.waitForTimeout(400);
  check('skip: the first press only arms it', /Press again/.test(await p.textContent('#chainSkip')));
  const t1 = Date.now();
  await p.click('#chainSkip');
  let msg = '';
  for (let i = 0; i < 100; i++) { msg = await p.textContent('#chainSkipMsg'); if (/Done\.|try again|couldn't|error/i.test(msg)) break; await sleep(1000); }
  const took = Math.round((Date.now() - t1) / 1000);
  check('skip: the second press is answered within 90 seconds, and says the newest block', /Done\./.test(msg) && /newest block/.test(msg) && took <= 90, { msg, took });
  console.log('     the second press took ' + took + ' s');
  h = await health();
  check('skip: while it waits for the reader, Skip ahead is closed', h.can_skip === false, h);
  const again = await p.evaluate(async () => { const r = await fetch('/v1/creator/skip-ahead', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ session }) }); return { status: r.status, body: await r.json().catch(() => null) }; });
  check('skip: a second request gets the same answer without asking the node again', again.status === 200 && again.body && again.body.ok === true && again.body.waiting === true && again.body.to_kind === 'tip', again);

  // Pages answer again: the reader takes the skip at the start of its next round.
  fs.unlinkSync(HANG);
  const t2 = Date.now();
  let back = null;
  while (Date.now() - t2 < 200000) {
    h = await health();
    if (h.error === null && h.can_skip === false && h.last_read_s_ago < 10 && h.synced) { back = Math.round((Date.now() - t2) / 1000); break; }
    await sleep(3000);
  }
  check('after: the site reads again from the newest block within a round', back !== null && back <= 150, { back, h });
  console.log('     reading again after ' + back + ' s');
  const second = await p.evaluate(async () => { const r = await fetch('/v1/creator/skip-ahead', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ session }) }); return { status: r.status, text: await r.text() }; });
  check('after: the skip was taken, and a site that reads fine refuses another', second.status >= 400 && /nothing to skip/i.test(second.text), second);
  await p.evaluate(() => loadChain()); await p.waitForTimeout(1500);
  bn = await banner();
  check('after: no banner', !bn.on, bn);
  check('no script errors', errs.length === 0, errs);
  await b.close();
  console.log(ok ? 'STUCK OK' : 'SOMETHING FAILED');
  process.exit(ok ? 0 : 1);
})().catch((e) => { console.error(e); try { fs.unlinkSync(HANG); } catch {} process.exit(1); });
