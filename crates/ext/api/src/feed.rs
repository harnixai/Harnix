//! What the hub records of sessions, as an extension that observes them reads it: each turn's
//! record as it settles, each task's as it finishes ([`SessionRecord`]).
//!
//! A feed is bounded: one that falls [`RECORDS_CAPACITY`](crate::RECORDS_CAPACITY) records behind loses the oldest it has
//! not read and is told how many ([`FeedItem::Dropped`]), so a slow reader never holds up the hub
//! and always knows what it missed.

use std::sync::Arc;

use harnix_contract::s1::SessionRecord;
use tokio::sync::broadcast;

/// One thing a feed says.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum FeedItem {
    Record(Arc<SessionRecord>),
    /// This many records were dropped since the last read: the reader fell behind.
    Dropped(u64),
}

/// Every session's records from the moment it was asked for ([`ExtensionContext::turns`]).
///
/// [`ExtensionContext::turns`]: crate::ExtensionContext::turns
pub struct TurnFeed {
    rx: broadcast::Receiver<Arc<SessionRecord>>,
    dropped: u64,
}

impl TurnFeed {
    pub(crate) fn new(rx: broadcast::Receiver<Arc<SessionRecord>>) -> Self {
        Self { rx, dropped: 0 }
    }

    /// The next record, or how many were dropped before it; `None` once the process is closing
    /// and there will be no more.
    pub async fn recv(&mut self) -> Option<FeedItem> {
        let got = self.rx.recv().await;
        self.read(got.map_err(|e| match e {
            broadcast::error::RecvError::Lagged(n) => Some(n),
            broadcast::error::RecvError::Closed => None,
        }))
    }

    /// [`TurnFeed::recv`] without waiting: `None` when there is nothing to read now.
    pub fn try_recv(&mut self) -> Option<FeedItem> {
        let got = self.rx.try_recv();
        self.read(got.map_err(|e| match e {
            broadcast::error::TryRecvError::Lagged(n) => Some(n),
            _ => None,
        }))
    }

    /// How many records this feed has dropped in all.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    fn read(&mut self, got: Result<Arc<SessionRecord>, Option<u64>>) -> Option<FeedItem> {
        match got {
            Ok(record) => Some(FeedItem::Record(record)),
            Err(Some(n)) => {
                self.dropped += n;
                Some(FeedItem::Dropped(n))
            }
            Err(None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use harnix_contract::s1::{TaskRecord, TurnRecord, RECORDS_CAPACITY};

    use super::*;

    fn turn(n: usize) -> Arc<SessionRecord> {
        Arc::new(SessionRecord::Turn(TurnRecord::new("main", "s", format!("t{n}"))))
    }

    fn turn_id(item: Option<FeedItem>) -> String {
        match item {
            Some(FeedItem::Record(record)) => match &*record {
                SessionRecord::Turn(t) => t.turn_id.clone(),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    /// A reader that keeps up reads every record in order; one that falls behind is told how many
    /// it lost, then reads on from the oldest still held, and never holds the sender up.
    #[tokio::test]
    async fn a_reader_that_falls_behind_is_told_how_many_it_lost() {
        let (tx, rx) = broadcast::channel(RECORDS_CAPACITY);
        let mut feed = TurnFeed::new(rx);
        tx.send(turn(0)).unwrap();
        assert_eq!(turn_id(feed.recv().await), "t0");
        assert_eq!(feed.try_recv(), None, "nothing more yet");

        let over = 5;
        for n in 1..=RECORDS_CAPACITY + over {
            tx.send(turn(n)).unwrap();
        }
        assert_eq!(feed.recv().await, Some(FeedItem::Dropped(over as u64)));
        assert_eq!(turn_id(feed.recv().await), format!("t{}", over + 1));
        assert_eq!(feed.dropped(), over as u64);
        let mut read = 1;
        while let Some(item) = feed.try_recv() {
            assert!(matches!(item, FeedItem::Record(_)));
            read += 1;
        }
        assert_eq!(read, RECORDS_CAPACITY);

        tx.send(Arc::new(SessionRecord::Task(TaskRecord::new("main", "s", "k")))).unwrap();
        assert!(matches!(feed.recv().await, Some(FeedItem::Record(r)) if matches!(&*r, SessionRecord::Task(_))));
        drop(tx);
        assert_eq!(feed.recv().await, None, "no more once the hub is gone");
    }
}
