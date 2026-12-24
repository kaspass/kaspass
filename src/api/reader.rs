//! One read of the network for all of a site's plans (update 109).
//!
//! What happened on Testnet-10, Dec 21 to 23, 2026 (about 1,000 transactions a second): a site
//! with two plans never caught up while a site with one always did, and a site that was behind
//! grew to 2 GB. Why:
//! - every plan has its own cursor, and a page read from the node was only shared between plans
//!   whose cursors were equal. Two plans made at different times never got equal cursors, so each
//!   read the whole network's transactions for itself;
//! - a page moves a reader about 25 seconds of chain forward however far behind it is (the node
//!   bounds its answers: `get_blocks` to its merge-set limit plus one blocks), so a site only
//!   catches up while a page takes less than that to fetch and read. Twice the reading was enough
//!   to lose that race;
//! - the page cache kept up to 64 pages. Behind on a busy network a page is tens of megabytes.
//!
//! So:
//! - `align`: at the start of a round, plans whose cursors differ but are close together move
//!   back to the oldest of them, and read one stream from there. Moving a cursor back never skips
//!   anything: the indexer remembers its own transactions by id (it already reads from its saved
//!   spot again after every restart);
//! - `read_pages`: pages are read step by step for all plans together, and the cache is emptied
//!   after every step, so it holds one page for each different cursor and no more;
//! - a page that failed in a step isn't asked for again by the next plan with the same cursor.

use super::*;
use kaspa_consensus_core::Hash;

/// Plans whose cursors are at most this far apart (in blue score: 600 a minute at ten blocks a
/// second) read one stream. A plan further ahead than this keeps its own, so one plan far behind
/// can't hold the others back.
pub const ALIGN_WITHIN: u64 = 6_000;

type Page = Arc<(Vec<(kaspa_consensus_core::tx::Transaction, i64)>, Option<Hash>, bool)>;

/// Pages read from the node in the current step, shared by the plans whose cursor they start at.
#[derive(Default)]
pub struct PageCache {
    pages: HashMap<Option<Hash>, Page>,
    /// Cursors whose page failed in this step, with the error, so the next plan doesn't wait for
    /// the same failure again.
    failed: HashMap<Option<Hash>, String>,
}

impl PageCache {
    /// Reads the next page for one plan and moves its cursor. True when it has caught up.
    pub async fn step(&mut self, ix: &mut Indexer, chain: &tokio::sync::Mutex<Chain>, cursor: &mut Option<Hash>) -> Result<bool> {
        let page = match self.pages.get(cursor) {
            Some(p) => p.clone(),
            None => {
                if let Some(e) = self.failed.get(cursor) {
                    anyhow::bail!("{e}");
                }
                let c = chain.lock().await;
                let read = tokio::time::timeout(PAGE_TIMEOUT, c.blocks_page(*cursor)).await;
                drop(c);
                let read = read.map_err(|_| anyhow::anyhow!("the node took over {} s to answer; trying again", PAGE_TIMEOUT.as_secs())).and_then(|r| r);
                match read {
                    Ok(p) => {
                        let p = Arc::new(p);
                        self.pages.insert(*cursor, p.clone());
                        p
                    }
                    Err(e) => {
                        self.failed.insert(*cursor, format!("{e:#}"));
                        return Err(e);
                    }
                }
            }
        };
        for (tx, t) in &page.0 {
            ix.process_at(tx, *t);
        }
        chainwatch::note_page(page.0.iter().map(|(_, t)| *t).max(), page.2, wall_ms());
        let advanced = page.1 != *cursor;
        *cursor = page.1;
        Ok(page.2 || !advanced)
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.failed.clear();
    }

    /// Transactions held right now (tests: the cache never holds more than one step's pages).
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.pages.values().map(|p| p.0.len()).sum()
    }
}

/// Which cursors move, and where to: cursors within `within` of the oldest in their group move to
/// it. `scores` are the blocks' blue scores; a cursor without one stays where it is. Pure, so the
/// rule can be tested by itself.
///
/// `may_host`: false for a plan that must be left out altogether (behind the node's history).
/// `may_move`: false also for a plan whose cursor has never been read from (its start block, or
/// where a skip ahead put it). Such a cursor can be the place others move back to, but it never
/// moves itself: a start block is the newest block of its moment, not yet a settled chain block,
/// and reading from that exact block is what is known to cover everything after it. A cursor that
/// came out of a read is a settled chain block with everything up to it read, so reading again
/// from any older block covers it.
pub fn plan_moves(cursors: &[Option<Hash>], may_move: &[bool], may_host: &[bool], scores: &HashMap<Hash, u64>, within: u64) -> Vec<Option<Hash>> {
    let mut known: Vec<(u64, Hash)> = Vec::new();
    for (c, ok) in cursors.iter().zip(may_host) {
        if let (Some(c), true) = (c, *ok) {
            if let Some(s) = scores.get(c) {
                if !known.contains(&(*s, *c)) {
                    known.push((*s, *c));
                }
            }
        }
    }
    known.sort();
    // Oldest first: each cursor joins the group of the oldest one it is close enough to.
    let mut to: HashMap<Hash, Hash> = HashMap::new();
    let mut base: Option<(u64, Hash)> = None;
    for (s, c) in known {
        match base {
            Some((bs, bc)) if s - bs <= within => {
                to.insert(c, bc);
            }
            _ => base = Some((s, c)),
        }
    }
    cursors.iter().zip(may_move.iter().zip(may_host)).map(|(c, (mv, host))| if *mv && *host { c.and_then(|c| to.get(&c).copied()) } else { None }).collect()
}

/// Moves plans that are close together back to the oldest of them, so they read one stream.
/// Returns how many moved. Asks the node only while cursors differ (in step, nothing is asked).
/// `may_move` and `may_host`: see `plan_moves`.
pub async fn align(chain: &Chain, cursors: &mut [Option<Hash>], may_move: &[bool], may_host: &[bool], scores: &mut HashMap<Hash, u64>) -> usize {
    let mut distinct: Vec<Hash> = Vec::new();
    for (c, ok) in cursors.iter().zip(may_host) {
        if let (Some(c), true) = (c, *ok) {
            if !distinct.contains(c) {
                distinct.push(*c);
            }
        }
    }
    if distinct.len() < 2 {
        return 0;
    }
    if scores.len() > 512 {
        scores.retain(|h, _| distinct.contains(h));
    }
    for h in &distinct {
        if !scores.contains_key(h) {
            // A block the node can't place (unknown, or out of its history) is left where it is.
            if let Ok(Ok(s)) = tokio::time::timeout(std::time::Duration::from_secs(10), chain.blue_score(*h)).await {
                scores.insert(*h, s);
            }
        }
    }
    let moves = plan_moves(cursors, may_move, may_host, scores, ALIGN_WITHIN);
    let mut n = 0;
    for (c, m) in cursors.iter_mut().zip(moves) {
        if let Some(m) = m {
            *c = Some(m);
            n += 1;
        }
    }
    n
}

/// Reads up to `max_pages` pages for every plan, one step at a time: in a step each plan takes
/// the page at its cursor (plans with the same cursor share it), then the cache is emptied. A
/// plan stops for this round when it has caught up or its page failed; the others go on.
/// One result for each plan, in order.
pub async fn read_pages(pages: &mut PageCache, ixs: &mut [&mut Indexer], chain: &tokio::sync::Mutex<Chain>, cursors: &mut [Option<Hash>], max_pages: usize) -> Vec<Result<()>> {
    let n = ixs.len();
    let mut out: Vec<Option<Result<()>>> = (0..n).map(|_| None).collect();
    for _ in 0..max_pages {
        let mut busy = false;
        for i in 0..n {
            if out[i].is_some() {
                continue;
            }
            match pages.step(ixs[i], chain, &mut cursors[i]).await {
                Ok(true) => out[i] = Some(Ok(())),
                Ok(false) => busy = true,
                Err(e) => out[i] = Some(Err(e)),
            }
            progress_if_ok(&out[i]);
        }
        pages.clear();
        if !busy {
            break;
        }
    }
    // Still catching up after `max_pages`: fine for this round; what the site shows is refreshed
    // and the next round reads on.
    out.into_iter().map(|r| r.unwrap_or(Ok(()))).collect()
}

/// A page that was read counts as progress for the watchdog; a failed one doesn't.
fn progress_if_ok(r: &Option<Result<()>>) {
    if !matches!(r, Some(Err(_))) {
        progress_now();
    }
}
