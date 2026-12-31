use std::collections::VecDeque;

use a3_core::{Entry, News, OrderId, RepoId};
use a3_gateway::Told;
use tokio::sync::broadcast;

const KEPT: usize = 5_000;
const BEHIND: usize = 1_024;

pub(crate) struct Feed {
    entries: VecDeque<Entry>,
    last: u64,
    telling: broadcast::Sender<Told>,
}

impl Feed {
    pub const LOADED: i64 = 5_000;

    pub fn new(entries: Vec<Entry>, last: u64) -> Self {
        Self { entries: entries.into(), last, telling: broadcast::Sender::new(BEHIND) }
    }

    pub fn number(&mut self, repo: &RepoId, news: Vec<News>) -> Vec<Entry> {
        let numbered = (self.last + 1..).zip(news);
        let numbered = numbered.map(|(seq, news)| Entry { seq, repo: repo.clone(), news });
        let numbered: Vec<_> = numbered.collect();
        self.last = numbered.last().map_or(self.last, |entry| entry.seq);
        numbered
    }

    pub fn tell(&mut self, entries: Vec<Entry>) {
        for entry in entries {
            self.entries.push_back(entry.clone());
            if self.telling.receiver_count() > 0 {
                drop(self.telling.send(Told::News(entry)));
            }
        }
        let extra = self.entries.len().saturating_sub(KEPT);
        self.entries.drain(..extra);
    }

    pub fn changed(&self) {
        if self.telling.receiver_count() > 0 {
            drop(self.telling.send(Told::Changed));
        }
    }

    pub fn follow(
        &self,
        repo: &RepoId,
        after: Option<u64>,
    ) -> (Option<Vec<Entry>>, broadcast::Receiver<Told>) {
        let coming = self.telling.subscribe();
        let Some(after) = after else { return (Some(Vec::new()), coming) };
        let oldest = self.entries.front().map_or(self.last + 1, |entry| entry.seq);
        let complete = after + 1 >= oldest && after <= self.last;
        let missed = self.entries.iter().filter(|entry| entry.seq > after && entry.repo == *repo).cloned();
        (complete.then(|| missed.collect()), coming)
    }

    pub fn about(&self, repo: &RepoId, order: OrderId) -> Vec<Entry> {
        let about = self.entries.iter().filter(|entry| entry.news.order == order && entry.repo == *repo);
        about.cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use a3_core::{News, NewsKind, OrderId, RepoId};

    use super::{Feed, KEPT};

    fn news(order: u64) -> News {
        News { order: OrderId(order), at_ms: 1, kind: NewsKind::Finished }
    }

    #[test]
    fn whoever_comes_back_gets_what_was_missed_or_is_told_to_start_over() {
        let (game, tool) = (RepoId::parse("a/game").unwrap(), RepoId::parse("a/tool").unwrap());
        let mut feed = Feed::new(Vec::new(), 7);
        let entries = feed.number(&game, vec![news(1), news(2), news(1)]);
        assert_eq!(entries.iter().map(|entry| entry.seq).collect::<Vec<_>>(), [8, 9, 10]);
        feed.tell(entries);
        let missed = |feed: &Feed, after| feed.follow(&game, after).0.map(|missed| missed.len());
        assert_eq!(missed(&feed, None), Some(0));
        assert_eq!(missed(&feed, Some(8)), Some(2));
        assert_eq!(missed(&feed, Some(10)), Some(0));
        assert_eq!(missed(&feed, Some(7)), Some(3));
        assert_eq!((missed(&feed, Some(6)), missed(&feed, Some(11))), (None, None));
        assert_eq!(feed.about(&game, OrderId(1)).len(), 2);
        assert_eq!(feed.follow(&tool, Some(7)).0, Some(Vec::new()), "别的项目的事不说");
        assert!(feed.about(&tool, OrderId(1)).is_empty());
        let many = feed.number(&tool, (0..KEPT).map(|_| news(3)).collect());
        feed.tell(many);
        assert_eq!(missed(&feed, Some(8)), None);
    }
}
