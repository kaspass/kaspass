//! The block reader and the indexer against transactions that sit in a block but never take
//! effect, a node whose coin list is a moment behind, and a lost sales lane. (From Fable's
//! security review of update 88, finding M1: these tests showed the problem; they now show the fix.)

use super::*;

fn sim_world(tag: &str) -> (Ctx, Chain) {
    let home = std::env::temp_dir().join(format!("kaspass-chain-test-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let cx = Ctx {
        creator: wallet_from_secret("creator", SecretKey::from_slice(&[0x11; 32]).unwrap()),
        alice: wallet_from_secret("alice", SecretKey::from_slice(&[0x22; 32]).unwrap()),
        bob: wallet_from_secret("bob", SecretKey::from_slice(&[0x33; 32]).unwrap()),
        fee: wallet_from_secret("fee", SecretKey::from_slice(&[0x44; 32]).unwrap()),
        home,
    };
    let mut utxos = HashMap::new();
    for (i, w) in [&cx.creator, &cx.alice, &cx.bob].into_iter().enumerate() {
        utxos.insert(TransactionOutpoint::new(Hash::from_bytes([i as u8 + 1; 32]), 0), UtxoEntry::new(1_000 * SOMPI, w.spk.clone(), 0, false, None));
    }
    (cx, Chain::Sim(Sim { utxos, now: 1_800_000_000_000, blocks: vec![], block_times: vec![], clock: None, rejected: Default::default(), prune_below: 0, drop_reads: Default::default(), reads: Default::default(), page_limit: 0 }))
}

/// A block the node hands out, holding a transaction that was never accepted (the coin set does
/// not change, and the node doesn't list it as accepted).
fn mined_but_not_accepted(chain: &mut Chain, tx: &Transaction) {
    if let Chain::Sim(s) = chain {
        s.blocks.push(tx.clone());
        s.block_times.push(s.now);
        s.rejected.insert(tx.id());
    }
}

/// An accepted transaction whose coins the node's coin list doesn't show yet (a node a moment behind).
fn accepted_but_coin_list_behind(chain: &mut Chain, tx: &Transaction) {
    if let Chain::Sim(s) = chain {
        s.blocks.push(tx.clone());
        s.block_times.push(s.now);
    }
}

/// The coin list catches up with `tx`.
fn coin_list_catches_up(chain: &mut Chain, tx: &Transaction) {
    let Chain::Sim(sim) = chain else { unreachable!() };
    for inp in &tx.inputs {
        sim.utxos.remove(&inp.previous_outpoint).expect("input was unspent");
    }
    for (i, o) in tx.outputs.iter().enumerate() {
        sim.utxos.insert(TransactionOutpoint::new(tx.id(), i as u32), UtxoEntry::new(o.value, o.script_public_key.clone(), 0, false, o.covenant.map(|c| c.covenant_id)));
    }
}

async fn v5_tier(cx: &Ctx, chain: &mut Chain, st: &mut State) -> Result<()> {
    let voucher = wallet_from_secret("voucher", SecretKey::from_slice(&[0x77; 32])?);
    let recovery = wallet_from_secret("w66", SecretKey::from_slice(&[0x66; 32])?);
    let rid = sim_owner_record(cx, chain, &cx.home, &recovery).await?;
    let fee = Fee { address: cx.fee.addr.to_string(), bps: DEFAULT_FEE_BPS, min: SOMPI / 10 };
    let v5 = V4 { auto_window_ms: MINUTE, voucher_key_hash: voucher.id.to_string(), max_discount_bps: shop::V5_MAX_DISCOUNT_BPS, record_id: Some(rid.to_string()), self_trial: false };
    let tier = Tier { period_ms: 10 * MINUTE, trial_ms: 0, resellable: false, royalty: 0, bond: SOMPI, max_ahead_ms: 20 * MINUTE, fee: Some(fee), v4: Some(v5) };
    let lane = Lane { voucher: None, price: 2 * SOMPI, life: 0, credit: false, remaining: -1, term_price: 0, term_ms: 0 };
    op_launch(cx, chain, st, tier, lane).await
}

/// An unaccepted purchase (its funding coin was spent by a competing transaction first) changes
/// nothing: the lane stays, and no sale is logged.
#[tokio::test]
async fn unaccepted_purchase_changes_nothing() -> Result<()> {
    let (cx, mut chain) = sim_world("unaccepted");
    let mut st = State::default();
    v5_tier(&cx, &mut chain, &mut st).await?;
    op_sale(&cx, &mut chain, &mut st, Sale::Monthly, false).await?;
    let card = make_card(&cx, &st)?;
    let start: Hash = card.start_hash.parse().unwrap();
    let mut ix = indexer::Indexer::new(card.clone())?;
    let mut cursor = Some(start);
    indexer::scan(&mut ix, &chain, &mut cursor).await?;
    let lanes = ix.verified_lanes(&chain).await?;
    assert_eq!(lanes.len(), 1);
    let real_lane = (lanes[0].txid.clone(), lanes[0].index);
    let events_before = ix.events().len();

    let b = sale_tx(&cx.creator.c(), &chain, &st, Sale::Monthly, false, cx.bob.id, "bob", Payer::Key(cx.bob.clone()), None).await?;
    mined_but_not_accepted(&mut chain, &b.tx);
    indexer::scan(&mut ix, &chain, &mut cursor).await?;
    let after = ix.verified_lanes(&chain).await?;
    assert_eq!(after.iter().map(|l| (l.txid.clone(), l.index)).collect::<Vec<_>>(), vec![real_lane.clone()], "the lane is still known");
    assert_eq!(ix.events().len(), events_before, "no sale that never happened");

    // A full rescan agrees.
    let mut ix2 = indexer::Indexer::new(card)?;
    let mut c2 = Some(start);
    indexer::scan(&mut ix2, &chain, &mut c2).await?;
    assert_eq!(ix2.verified_lanes(&chain).await?.len(), 1);
    assert_eq!(ix2.events().len(), events_before);
    Ok(())
}

/// A throwaway transaction that only names the lane coin as an input (a miner could put one in a
/// block; it can never be accepted) doesn't remove the lane.
#[tokio::test]
async fn junk_transaction_naming_the_lane_is_ignored() -> Result<()> {
    let (cx, mut chain) = sim_world("junk");
    let mut st = State::default();
    v5_tier(&cx, &mut chain, &mut st).await?;
    let card = make_card(&cx, &st)?;
    let start: Hash = card.start_hash.parse().unwrap();
    let mut ix = indexer::Indexer::new(card)?;
    let mut cursor = Some(start);
    indexer::scan(&mut ix, &chain, &mut cursor).await?;
    let lanes = ix.verified_lanes(&chain).await?;
    assert_eq!(lanes.len(), 1);
    let op = TransactionOutpoint::new(lanes[0].txid.parse().unwrap(), lanes[0].index);
    let mut junk = Transaction::new_non_finalized(
        TX_VERSION,
        vec![TransactionInput::new_with_compute_budget(op, vec![], 0, 0)],
        vec![TransactionOutput { value: 1, script_public_key: cx.bob.spk.clone(), covenant: None }],
        0,
        Default::default(),
        0,
        vec![],
    );
    junk.finalize();
    mined_but_not_accepted(&mut chain, &junk);
    indexer::scan(&mut ix, &chain, &mut cursor).await?;
    assert_eq!(ix.verified_lanes(&chain).await?.len(), 1, "the lane is kept");
    Ok(())
}

/// A pass the node's coin list doesn't show yet is waited for, and shows once the list catches up.
#[tokio::test]
async fn new_pass_is_waited_for_while_the_coin_list_is_behind() -> Result<()> {
    let (cx, mut chain) = sim_world("behind");
    let mut st = State::default();
    v5_tier(&cx, &mut chain, &mut st).await?;
    let card = make_card(&cx, &st)?;
    let start: Hash = card.start_hash.parse().unwrap();
    let mut ix = indexer::Indexer::new(card)?;
    let mut cursor = Some(start);
    indexer::scan(&mut ix, &chain, &mut cursor).await?;

    let b = sale_tx(&cx.creator.c(), &chain, &st, Sale::Monthly, false, cx.alice.id, "alice", Payer::Key(cx.alice.clone()), None).await?;
    accepted_but_coin_list_behind(&mut chain, &b.tx);
    indexer::scan(&mut ix, &chain, &mut cursor).await?;
    let now = chain.now_ms().await?;
    assert!(ix.verified(&chain, now).await?.is_empty(), "not shown while the coin isn't there");

    coin_list_catches_up(&mut chain, &b.tx);
    let passes = ix.verified(&chain, now + 60_000).await?;
    assert_eq!(passes.len(), 1, "alice's pass shows once the coin is there");
    assert_eq!(passes[0].txid, b.tx.id().to_string());

    // A coin that never shows is given up on after the grace period.
    let c = sale_tx(&cx.creator.c(), &chain, &st, Sale::Monthly, false, cx.bob.id, "bob", Payer::Key(cx.bob.clone()), None).await?;
    accepted_but_coin_list_behind(&mut chain, &c.tx);
    indexer::scan(&mut ix, &chain, &mut cursor).await?;
    let later = now + 11 * 60_000;
    assert_eq!(ix.verified(&chain, later).await?.len(), 1, "only alice's");
    coin_list_catches_up(&mut chain, &c.tx);
    assert_eq!(ix.verified(&chain, later).await?.len(), 1, "bob's was given up on after 10 minutes");
    Ok(())
}

/// If the index ever loses the lane while its coin is still there, it's found again at its
/// address, and kept across a restart from saved progress.
#[tokio::test]
async fn lost_lane_is_found_again_at_its_address() -> Result<()> {
    let (cx, mut chain) = sim_world("refind");
    let mut st = State::default();
    v5_tier(&cx, &mut chain, &mut st).await?;
    let card = make_card(&cx, &st)?;
    let start: Hash = card.start_hash.parse().unwrap();
    let mut ix = indexer::Indexer::new(card.clone())?;
    let mut cursor = Some(start);
    indexer::scan(&mut ix, &chain, &mut cursor).await?;
    let real = ix.verified_lanes(&chain).await?.remove(0);
    let op = TransactionOutpoint::new(real.txid.parse().unwrap(), real.index);
    // Make the index believe the lane was spent, while the coin stays (any mismatch between what
    // was read and the coin set).
    let mut junk = Transaction::new_non_finalized(
        TX_VERSION,
        vec![TransactionInput::new_with_compute_budget(op, vec![], 0, 0)],
        vec![TransactionOutput { value: 1, script_public_key: cx.bob.spk.clone(), covenant: None }],
        0,
        Default::default(),
        0,
        vec![],
    );
    junk.finalize();
    ix.process(&junk);
    let lanes = ix.verified_lanes(&chain).await?;
    assert_eq!(lanes.len(), 1, "found again");
    assert_eq!((lanes[0].txid.clone(), lanes[0].index), (real.txid.clone(), real.index));

    let file = cx.home.join("scan-cache-refind.json");
    ix.save_cache(&file, cursor.unwrap())?;
    let mut again = indexer::Indexer::new(indexer::TierCard { known_lane: None, ..card })?;
    let mut c2 = again.load_cache(&file);
    indexer::scan(&mut again, &chain, &mut c2).await?;
    assert_eq!(again.verified_lanes(&chain).await?.len(), 1, "kept after a restart");
    Ok(())
}

// ---- The live block reader's choice of what to read, against node answers it may give ----

fn tx_paying(v: u64, coinbase: bool) -> Transaction {
    let mut t = Transaction::new_non_finalized(
        TX_VERSION,
        vec![],
        vec![TransactionOutput { value: v, script_public_key: ScriptPublicKey::from_vec(0, vec![0x51]), covenant: None }],
        0,
        if coinbase { kaspa_consensus_core::subnets::SUBNETWORK_ID_COINBASE } else { Default::default() },
        0,
        vec![],
    );
    t.finalize();
    t
}

fn chain_hash(n: u8) -> Hash {
    Hash::from_bytes([n; 32])
}

/// Two confirmed chain blocks, everything in hand: both are read, coinbases are left out, and the
/// reader reports it's caught up (so the server's round ends even while new blocks keep coming).
#[test]
fn reader_reports_caught_up_once_everything_listed_is_read() {
    let (a, b) = (chain_hash(1), chain_hash(2));
    let (t1, t2, cb) = (tx_paying(1, false), tx_paying(2, false), tx_paying(3, true));
    let bodies: HashMap<TransactionId, Vec<(Transaction, i64)>> = [(t1.id(), vec![(t1.clone(), 10)]), (t2.id(), vec![(t2.clone(), 20)]), (cb.id(), vec![(cb.clone(), 20)])].into_iter().collect();
    let accepted = vec![(a, vec![cb.id(), t1.id()]), (b, vec![t2.id()])];
    let in_bulk = [a, b].into_iter().collect();
    let (txs, last, caught_up) = pick_accepted(chain_hash(0), &[a, b], &accepted, false, &in_bulk, &bodies).unwrap();
    assert_eq!(txs.iter().map(|(t, _)| t.id()).collect::<Vec<_>>(), vec![t1.id(), t2.id()]);
    assert_eq!(last, b);
    assert!(caught_up);
}

/// The node lists more chain blocks than the bulk read holds, or pages its accepted list shorter
/// than its chain list: the reader stops at the last complete block and says there's more.
#[test]
fn reader_stops_at_the_last_complete_block_and_says_more_is_coming() {
    let (a, b, c) = (chain_hash(1), chain_hash(2), chain_hash(3));
    let (t1, t2) = (tx_paying(1, false), tx_paying(2, false));
    let bodies: HashMap<TransactionId, Vec<(Transaction, i64)>> = [(t1.id(), vec![(t1.clone(), 10)])].into_iter().collect();
    // b's block isn't in the bulk read.
    let in_bulk = [a].into_iter().collect();
    let (txs, last, caught_up) = pick_accepted(chain_hash(0), &[a, b], &[(a, vec![t1.id()]), (b, vec![t2.id()])], false, &in_bulk, &bodies).unwrap();
    assert_eq!((txs.len(), last, caught_up), (1, a, false));
    // The accepted list covers fewer chain blocks than the chain list.
    let in_bulk = [a, b, c].into_iter().collect();
    let (_, last, caught_up) = pick_accepted(chain_hash(0), &[a, b, c], &[(a, vec![t1.id()])], false, &in_bulk, &bodies).unwrap();
    assert_eq!((last, caught_up), (a, false));
    // A body missing for the second block: stop before it.
    let (_, last, caught_up) = pick_accepted(chain_hash(0), &[a, b], &[(a, vec![t1.id()]), (b, vec![t2.id()])], false, &[a, b].into_iter().collect(), &bodies).unwrap();
    assert_eq!((last, caught_up), (a, false));
}

/// After the cursor fell off the chain only the first new chain block is read (its merge set was
/// fetched on its own); a node that lists chain blocks without accepted lists is an error, not a skip.
#[test]
fn reader_handles_an_off_chain_cursor_and_a_wrong_answer() {
    let (a, b) = (chain_hash(1), chain_hash(2));
    let (t1, t2) = (tx_paying(1, false), tx_paying(2, false));
    let bodies: HashMap<TransactionId, Vec<(Transaction, i64)>> = [(t1.id(), vec![(t1.clone(), 10)]), (t2.id(), vec![(t2.clone(), 20)])].into_iter().collect();
    let in_bulk = [a, b].into_iter().collect();
    let (txs, last, caught_up) = pick_accepted(chain_hash(0), &[a, b], &[(a, vec![t1.id()]), (b, vec![t2.id()])], true, &in_bulk, &bodies).unwrap();
    assert_eq!((txs.len(), last, caught_up), (1, a, false));
    assert!(pick_accepted(chain_hash(0), &[a, b], &[], false, &in_bulk, &bodies).is_err());
    // The first block's transaction isn't in hand even after its merge set was read: an error, so
    // the cursor doesn't move past a purchase it couldn't read.
    let t3 = tx_paying(3, false);
    assert!(pick_accepted(chain_hash(0), &[a], &[(a, vec![t3.id()])], false, &in_bulk, &bodies).is_err());
}

/// Update 105 (the testnet outage of Dec 1 to 3, 2026): a saved spot the node no longer has is
/// named once, the watchdog leaves the site alone, the creator's skip ahead lands on the node's
/// pruning point and reading goes on from there; a node that drops every read is left after a
/// few tries.
#[tokio::test]
async fn reader_names_a_pruned_spot_and_moves_off_a_dead_node() {
    use crate::api::chainwatch::{self, Next};
    let (_cx, mut chain) = sim_world("pruned");
    if let Chain::Sim(s) = &mut chain {
        s.prune_below = 3;
    }
    let lv = "pruned-level";
    let saved = Some(sim_cursor(1));
    let e = chain.blocks_page(saved).await.unwrap_err().to_string();
    assert!(e.contains("cannot find header"), "{e}");
    assert_eq!(chainwatch::read_failed(lv, &e, 1), Next::SayBehind);
    for t in 2..50 {
        let e = chain.blocks_page(saved).await.unwrap_err().to_string();
        assert_eq!(chainwatch::read_failed(lv, &e, t), Next::Quiet, "said once, not every 5 s");
    }
    assert!(!chainwatch::watchdog_may_restart(), "no restart loop");
    assert_eq!(chainwatch::error_of(lv), Some(chainwatch::BEHIND));
    let to = chain.pruning_point().await.unwrap();
    assert_eq!(to, sim_cursor(3));
    assert!(chain.blocks_page(Some(to)).await.is_ok(), "reading goes on from the pruning point");
    chainwatch::read_ok(lv);
    assert!(!chainwatch::behind_levels().contains(&lv.to_string()));

    let lv = "dead-node-level";
    if let Chain::Sim(s) = &chain {
        s.drop_reads.store(100, std::sync::atomic::Ordering::Relaxed);
    }
    let mut switched = 0;
    for t in 0..9 {
        let e = chain.blocks_page(Some(to)).await.unwrap_err().to_string();
        if chainwatch::read_failed(lv, &e, t) == Next::Switch {
            switched += 1;
        }
    }
    assert_eq!(switched, 3, "moves to another node every {} failed reads", chainwatch::FAILS_BEFORE_SWITCH);
    assert_eq!(chainwatch::error_of(lv), Some(chainwatch::NO_NODE));
    assert!(!chainwatch::behind_levels().contains(&lv.to_string()), "a dead link is still the watchdog's last resort, not the stuck state");
    chainwatch::read_ok(lv);
}

/// Update 107: a site pinned to one dead node (one `--node`, like both testnet sites on Dec 3 to
/// 5) moves to a working node from the public resolver and catches up. On 106 the move went from
/// the pinned node to the same node, so no read ever worked.
#[tokio::test]
async fn reader_pinned_to_a_dead_node_moves_to_the_resolver_and_catches_up() {
    use crate::api::chainwatch::{self, Next, NodePlan};
    fn node(dead: bool) -> Chain {
        let (_cx, mut c) = sim_world("pinned");
        if let Chain::Sim(s) = &mut c {
            for v in 1..=3 {
                s.blocks.push(tx_paying(v * SOMPI, false));
                s.block_times.push(1_800_000_000_000 + v as i64);
            }
            if dead {
                s.drop_reads.store(u32::MAX, std::sync::atomic::Ordering::Relaxed);
            }
        }
        c
    }
    let pinned = "wss://pinned.example/kaspa/testnet-10/wrpc/borsh".to_string();
    let mut plan = NodePlan::new(vec![pinned.clone()]);
    let mut chain = node(true);
    let mut current = pinned.clone();
    let mut cursor = Some(sim_cursor(0));
    let (mut read, mut moves, mut lines) = (0usize, 0, vec![]);
    let lv = "pinned-dead-level";
    for t in 0..20 {
        match chain.blocks_page(cursor).await {
            Ok((txs, next, done)) => {
                read += txs.len();
                cursor = next;
                chainwatch::read_ok(lv);
                plan.reset();
                if done {
                    break;
                }
            }
            Err(e) => {
                if chainwatch::read_failed(lv, &e.to_string(), t) == Next::Switch {
                    let (c, url, why) = crate::connect_other_via(&mut plan, &current, |n: Option<String>| {
                        let p = pinned.clone();
                        async move {
                            match n {
                                // The list's only node is the dead one.
                                Some(u) => Ok((node(u == p), u)),
                                None => Ok((node(false), "wss://resolver-picked.example/kaspa/testnet-10/wrpc/borsh".to_string())),
                            }
                        }
                    })
                    .await
                    .unwrap();
                    lines.push(chainwatch::moved_line(&current, &url, why));
                    chain = c;
                    current = url;
                    moves += 1;
                }
            }
        }
    }
    assert_eq!(moves, 1, "one move, after {} failed reads", chainwatch::FAILS_BEFORE_SWITCH);
    assert!(lines[0].contains("moved from wss://pinned") && lines[0].contains("to wss://resolver-picked"), "{lines:?}");
    assert_eq!(read, 3, "every block read from the working node");
    assert_eq!(cursor, Some(sim_cursor(3)));
    assert_eq!(chainwatch::error_of(lv), None);
}

/// Update 107: Skip ahead goes to the node's newest block on a test network, and to the oldest
/// kept block on mainnet (106 always went to the oldest kept block).
#[tokio::test]
async fn skip_ahead_point_is_the_tip_on_testnet_and_the_pruning_point_on_mainnet() {
    use crate::api::chainwatch::SkipTo;
    let (_cx, mut chain) = sim_world("skip-to");
    if let Chain::Sim(s) = &mut chain {
        for v in 1..=10 {
            s.blocks.push(tx_paying(v * SOMPI, false));
            s.block_times.push(1_800_000_000_000 + v as i64);
        }
        s.prune_below = 3;
    }
    assert_eq!(crate::skip_point(&chain, SkipTo::Tip).await.unwrap(), sim_cursor(10));
    assert_eq!(crate::skip_point(&chain, SkipTo::PruningPoint).await.unwrap(), sim_cursor(3));
    let (txs, next, done) = chain.blocks_page(Some(sim_cursor(10))).await.unwrap();
    assert!(txs.is_empty() && next == Some(sim_cursor(10)) && done, "from the tip there's nothing old left to read");
}

// ---- Update 109: one read of the network for all of a site's plans --------------------------------

fn filler(chain: &mut Chain, n: u64) {
    if let Chain::Sim(s) = chain {
        for v in 1..=n {
            s.blocks.push(tx_paying(v * SOMPI + 7, false));
            s.block_times.push(s.now);
        }
    }
}

fn sim_reads(chain: &Chain) -> u32 {
    match chain {
        Chain::Sim(s) => s.reads.load(std::sync::atomic::Ordering::Relaxed),
        _ => 0,
    }
}

/// Update 109 (the two-plan stall on Testnet-10, Dec 21 and 22, 2026): two plans whose cursors
/// differ (plans made at different times) are moved to the older cursor and then read every page
/// once between them. On 108 each read its own pages, so two plans read the network twice.
#[tokio::test]
async fn plans_made_at_different_times_share_one_read() -> Result<()> {
    use crate::api::reader::{self, PageCache};
    let (cx, mut chain) = sim_world("one-read");
    let mut st = State::default();
    v5_tier(&cx, &mut chain, &mut st).await?;
    let card = make_card(&cx, &st)?;
    let start: Hash = card.start_hash.parse().unwrap();
    filler(&mut chain, 3);
    let a = sale_tx(&cx.creator.c(), &chain, &st, Sale::Monthly, false, cx.alice.id, "alice", Payer::Key(cx.alice.clone()), None).await?;
    accepted_but_coin_list_behind(&mut chain, &a.tx);
    coin_list_catches_up(&mut chain, &a.tx);
    filler(&mut chain, 4);
    let total = match &chain {
        Chain::Sim(s) => s.blocks.len(),
        _ => unreachable!(),
    };
    if let Chain::Sim(s) = &mut chain {
        s.page_limit = 2;
    }
    // What one reader alone sees.
    let mut alone = indexer::Indexer::new(card.clone())?;
    let mut c0 = Some(start);
    indexer::scan(&mut alone, &chain, &mut c0).await?;
    let want_events = alone.events().len();
    assert!(want_events >= 1, "the sale is on the chain");

    // Two plans: one at its start, one a little further on (as if it had read one page before a restart).
    let mut ix_a = indexer::Indexer::new(card.clone())?;
    let mut ix_b = indexer::Indexer::new(card.clone())?;
    let later = sim_cursor(sim_index(start) + 2);
    {
        let mut warm = Some(start);
        indexer::scan_step(&mut ix_b, &chain, &mut warm).await?;
        assert_eq!(warm, Some(later));
    }
    let before = sim_reads(&chain);
    let mut cursors = vec![Some(later), Some(start)];
    let mut scores = HashMap::new();
    // The plan at its start block has never been read from: it doesn't move, the other moves back to it.
    let moved = reader::align(&chain, &mut cursors, &[true, false], &[true, true], &mut scores).await;
    assert_eq!(moved, 1, "the plan that is ahead moves back to the older cursor");
    assert_eq!(cursors, vec![Some(start), Some(start)]);

    let chain = tokio::sync::Mutex::new(chain);
    let mut pages = PageCache::default();
    let res = {
        let mut ixs: Vec<&mut indexer::Indexer> = vec![&mut ix_b, &mut ix_a];
        reader::read_pages(&mut pages, &mut ixs, &chain, &mut cursors, 50).await
    };
    assert!(res.iter().all(|r| r.is_ok()), "{res:?}");
    let chain = chain.into_inner();
    let pages_for_one = (total - sim_index(start)).div_ceil(2) as u32;
    let used = sim_reads(&chain) - before;
    assert!(used <= pages_for_one + 1, "one read for both plans: {used} pages asked for, one plan alone needs {pages_for_one}");
    assert_eq!(cursors[0], cursors[1], "in step from here on");
    assert_eq!(cursors[0], Some(sim_cursor(total)));
    assert_eq!(pages.held(), 0, "nothing is kept after a step");
    // Reading the first pages a second time counted nothing twice.
    assert_eq!(ix_b.events().len(), want_events, "the plan that was moved back");
    assert_eq!(ix_a.events().len(), want_events);
    assert_eq!(ix_b.verified_lanes(&chain).await?.len(), 1);
    Ok(())
}

/// Update 109: which cursors move. Close ones join the oldest of their group; a plan far ahead of
/// a stuck one keeps its own read; a plan that must be left alone (behind the node's history) is
/// neither moved nor moved to.
#[test]
fn close_plans_join_the_oldest_and_far_ones_stay() {
    use crate::api::reader::plan_moves;
    let h = |n: usize| Some(sim_cursor(n));
    let scores: HashMap<Hash, u64> = [(1usize, 100u64), (2, 160), (3, 9_000), (4, 9_050), (5, 40_000)].into_iter().map(|(n, s)| (sim_cursor(n), s)).collect();
    let all = [true; 5];
    let m = plan_moves(&[h(2), h(1), h(4), h(3), h(5)], &all, &all, &scores, 6_000);
    assert_eq!(m, vec![h(1), None, h(3), None, None], "2 joins 1, 4 joins 3, 5 is alone");
    // Never forward: the oldest of a group stays.
    let m = plan_moves(&[h(1), h(2)], &[true, true], &[true, true], &scores, 6_000);
    assert_eq!(m, vec![None, h(1)]);
    // In step already: nothing moves.
    assert_eq!(plan_moves(&[h(2), h(2)], &[true, true], &[true, true], &scores, 6_000), vec![None, None]);
    // A plan behind the node's history is left alone, and nobody is moved back to it.
    let m = plan_moves(&[h(1), h(2), h(3)], &[false, true, true], &[false, true, true], &scores, 100_000);
    assert_eq!(m, vec![None, None, h(2)]);
    // A block the node couldn't place has no score: it stays.
    let m = plan_moves(&[h(1), Some(sim_cursor(77))], &[true, true], &[true, true], &scores, 6_000);
    assert_eq!(m, vec![None, None]);
    // A cursor that was never read from (a new plan's start block) doesn't move, even to an older
    // block; others still move back to it when it is the older one.
    let m = plan_moves(&[h(1), h(2)], &[true, false], &[true, true], &scores, 6_000);
    assert_eq!(m, vec![None, None], "the unread start block stays where it is");
    let m = plan_moves(&[h(2), h(1)], &[true, false], &[true, true], &scores, 6_000);
    assert_eq!(m, vec![h(1), None], "the read cursor moves back to the unread start block");
}

/// Update 109: a page that fails is asked for once in a step, not once for every plan at that
/// cursor (on 108 each plan waited out the same 60 seconds).
#[tokio::test]
async fn a_failed_page_is_asked_for_once_per_step() -> Result<()> {
    use crate::api::reader::{self, PageCache};
    let (cx, mut chain) = sim_world("fail-once");
    let mut st = State::default();
    v5_tier(&cx, &mut chain, &mut st).await?;
    let card = make_card(&cx, &st)?;
    let start: Hash = card.start_hash.parse().unwrap();
    filler(&mut chain, 2);
    if let Chain::Sim(s) = &chain {
        s.drop_reads.store(100, std::sync::atomic::Ordering::Relaxed);
    }
    let before = sim_reads(&chain);
    let chain = tokio::sync::Mutex::new(chain);
    let (mut a, mut b, mut c) = (indexer::Indexer::new(card.clone())?, indexer::Indexer::new(card.clone())?, indexer::Indexer::new(card)?);
    let mut cursors = vec![Some(start); 3];
    let mut pages = PageCache::default();
    let res = {
        let mut ixs: Vec<&mut indexer::Indexer> = vec![&mut a, &mut b, &mut c];
        reader::read_pages(&mut pages, &mut ixs, &chain, &mut cursors, 50).await
    };
    assert!(res.iter().all(|r| r.is_err()), "every plan hears of the failure");
    assert_eq!(sim_reads(&*chain.lock().await) - before, 1, "but the node was asked once");
    assert_eq!(cursors, vec![Some(start); 3], "nobody moved");
    Ok(())
}

/// Update 109 (kaspass.app, Dec 22 and 23, 2026): on a test network Skip ahead also opens when
/// the node hasn't answered for a few minutes or the reader is more than ten minutes behind. On
/// mainnet it stays closed unless the saved spot is out of the node's history. On 108 it only
/// opened for that, so a stuck test site waited 36 hours.
#[test]
fn skip_ahead_opens_for_a_stuck_test_site_but_not_on_mainnet() {
    use crate::api::chainwatch::{skip_open, STUCK_LAG_MS, STUCK_NO_NODE_MS};
    let now = 1_800_000_000_000;
    // Behind the node's history: open everywhere, as before.
    assert!(skip_open(true, true, None, None, now));
    assert!(skip_open(false, true, None, None, now));
    // Mainnet: nothing else opens it.
    assert!(!skip_open(true, false, Some(now - 10 * STUCK_NO_NODE_MS), Some(10 * STUCK_LAG_MS), now));
    // A test network: the node not answering for long enough, or the reader far behind.
    assert!(!skip_open(false, false, Some(now - STUCK_NO_NODE_MS + 1), None, now), "not in the first minutes");
    assert!(skip_open(false, false, Some(now - STUCK_NO_NODE_MS), None, now));
    assert!(!skip_open(false, false, None, Some(STUCK_LAG_MS - 1), now));
    assert!(skip_open(false, false, None, Some(STUCK_LAG_MS), now));
    // Reading fine: closed.
    assert!(!skip_open(false, false, None, Some(0), now));
    assert!(!skip_open(false, false, None, None, now));
}

/// Update 110 (kaspass.app, Dec 24, 2026, the day 109 went on): three plans at three different
/// spots, every page timing out after 60 seconds. A round was three minutes and gave every plan
/// one failed read, so no plan had the three failed reads that make the `node_not_answering`
/// label before the watchdog's ten minutes, and Skip ahead never opened. Now three minutes
/// without a page open it on a test network, whatever the failed reads were called.
#[test]
fn skip_ahead_opens_after_three_minutes_without_a_page_whatever_the_reads_were_called() {
    use crate::api::chainwatch::{error_of, read_failed, read_ok, skip_open, stuck_label, Next, BEHIND, NO_NODE, STUCK_NO_NODE_MS};
    let start = 1_800_000_000_000; // the site started; no page since
    let open = |mainnet: bool, err: Option<&'static str>, since: Option<i64>, last_page: Option<i64>, now: i64| {
        let (e, s) = stuck_label(mainnet, err, since, last_page, now);
        skip_open(mainnet, e == Some(BEHIND), if e == Some(NO_NODE) { s } else { None }, None, now)
    };
    // What 109 waited for: a plan's label. Rounds one and two (three and six minutes after the
    // start) leave every plan with one and two failed reads and no label.
    let plans = ["t110-a", "t110-b", "t110-c"];
    let timeout = "the node took over 60 s to answer; trying again";
    for round in 1..=2i64 {
        for p in plans {
            assert_eq!(read_failed(p, timeout, start + round * 181_000), Next::Retry);
            assert_eq!(error_of(p), None, "no label after {round} failed read(s)");
        }
        assert!(!skip_open(false, false, None, None, start + round * 181_000), "109: closed after round {round}");
    }
    // Round three ends after nine minutes at the earliest: only then is there a label.
    for p in plans {
        assert_eq!(read_failed(p, timeout, start + 3 * 185_000), Next::Switch);
        assert_eq!(error_of(p), Some(NO_NODE));
        read_ok(p);
    }
    // 110: closed in the first three minutes, open from then on, with no label on any plan.
    let first_fail = start + 181_000;
    assert!(!open(false, None, None, Some(start), start + STUCK_NO_NODE_MS - 1));
    assert!(open(false, None, None, Some(start), start + STUCK_NO_NODE_MS));
    assert!(open(false, None, Some(first_fail), Some(start), first_fail));
    assert_eq!(stuck_label(false, None, Some(first_fail), Some(start), first_fail), (Some(NO_NODE), Some(start)), "/v1/health says so, since the last page");
    // A page read since: closed again, and the count starts at that page.
    let page = start + 5 * 60_000;
    assert!(!open(false, None, None, Some(page), page + STUCK_NO_NODE_MS - 1));
    assert_eq!(stuck_label(false, None, None, Some(page), page + 1_000), (None, None));
    assert!(open(false, None, None, Some(page), page + STUCK_NO_NODE_MS));
    // Before the reader has started there is nothing to count from.
    assert!(!open(false, None, None, None, start + 60 * 60_000));
    // A label a plan already carries stays as it is, with its own start.
    assert_eq!(stuck_label(false, Some(BEHIND), Some(first_fail), Some(start), first_fail + 60 * 60_000), (Some(BEHIND), Some(first_fail)));
    assert_eq!(stuck_label(false, Some(NO_NODE), Some(first_fail), Some(start), first_fail + 1), (Some(NO_NODE), Some(first_fail)));
    // Mainnet: nothing changes, however long no page came.
    assert_eq!(stuck_label(true, None, Some(first_fail), Some(start), start + 60 * 60_000), (None, Some(first_fail)));
    assert!(!open(true, None, Some(first_fail), Some(start), start + 60 * 60_000));
}

/// Update 110: a skip the creator approved waits for the reader's next round, and a round of
/// pages that time out is a minute for each plan. The watchdog used to restart the site in that
/// wait (ten minutes without a page), and the skip was gone. Now it holds off while a skip
/// waits, for at most a quarter of an hour.
#[test]
fn a_waiting_skip_keeps_the_watchdog_away_but_not_for_ever() {
    use crate::api::chainwatch::{skip_holds, SKIP_HOLD_MS};
    let approved = 1_800_000_000_000;
    assert!(!skip_holds(false, approved, approved + 1), "nothing waits: the watchdog works as before");
    assert!(skip_holds(true, approved, approved));
    assert!(skip_holds(true, approved, approved + SKIP_HOLD_MS - 1));
    assert!(!skip_holds(true, approved, approved + SKIP_HOLD_MS), "a reader that never comes round is restarted after all");
    // Longer than a round of timed-out pages on a site with a dozen plans (a minute each).
    assert!(SKIP_HOLD_MS >= 12 * 60_000 + 60_000);
}
