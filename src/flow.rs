//! A feasible flow in whole units: arcs with a least and a most, and a set of nodes that proves
//! there is none. Dinic's algorithm, without recursion, visiting arcs in the order added, so the
//! same network gives the same flow.

use std::collections::VecDeque;

struct Arc {
    to: usize,
    room: i128,
}

/// A network under construction. Arc *k* is stored at `2k`, its reverse at `2k + 1`.
pub(crate) struct Network {
    arcs: Vec<Arc>,
    out: Vec<Vec<usize>>,
    /// Per arc, the flow it starts with, as near to none as its range allows, and its reverse
    /// room then.
    start: Vec<(i128, i128)>,
    /// Per node, what the starting flows bring in less what they take out.
    excess: Vec<i128>,
}

/// No feasible flow: more must enter these nodes than can leave them.
pub(crate) struct Cut {
    /// Whether each node is in the set.
    pub(crate) inside: Vec<bool>,
    /// By how much.
    pub(crate) surplus: i128,
}

impl Network {
    pub(crate) fn new(nodes: usize) -> Network {
        Network {
            arcs: Vec::new(),
            out: (0..nodes + 2).map(|_| Vec::new()).collect(),
            start: Vec::new(),
            excess: vec![0; nodes],
        }
    }

    /// An arc that carries `least` to `most` units, `least <= most`; its number.
    pub(crate) fn arc(&mut self, from: usize, to: usize, least: i128, most: i128) -> usize {
        let start = 0.clamp(least, most);
        self.excess[to] += start;
        self.excess[from] -= start;
        self.start.push((start, start - least));
        self.link(from, to, most - start, start - least);
        self.start.len() - 1
    }

    fn link(&mut self, from: usize, to: usize, room: i128, back: i128) {
        self.out[from].push(self.arcs.len());
        self.arcs.push(Arc { to, room });
        self.out[to].push(self.arcs.len());
        self.arcs.push(Arc {
            to: from,
            room: back,
        });
    }

    /// The flow of every arc, by its number, with each node passing on what it gets; or a set
    /// of nodes that rules one out, the one with the largest surplus.
    pub(crate) fn solve(mut self) -> Result<Vec<i128>, Cut> {
        let nodes = self.excess.len();
        let (source, sink) = (nodes, nodes + 1);
        let mut missing = 0;
        for node in 0..nodes {
            let e = self.excess[node];
            if e > 0 {
                self.link(source, node, e, 0);
                missing += e;
            } else if e < 0 {
                self.link(node, sink, -e, 0);
            }
        }
        loop {
            let level = self.levels(source);
            if level[sink] == usize::MAX {
                break;
            }
            missing -= self.block(source, sink, &level);
        }
        if missing == 0 {
            return Ok(self
                .start
                .iter()
                .enumerate()
                .map(|(k, (start, back))| start + self.arcs[2 * k + 1].room - back)
                .collect());
        }
        let mut inside: Vec<bool> = self
            .levels(source)
            .into_iter()
            .map(|l| l != usize::MAX)
            .collect();
        inside.truncate(nodes);
        Err(Cut {
            inside,
            surplus: missing,
        })
    }

    /// Each node's distance from `source` over arcs with room; `usize::MAX` if out of reach.
    fn levels(&self, source: usize) -> Vec<usize> {
        let mut level = vec![usize::MAX; self.out.len()];
        level[source] = 0;
        let mut queue = VecDeque::from([source]);
        while let Some(node) = queue.pop_front() {
            for &a in &self.out[node] {
                let Arc { to, room } = self.arcs[a];
                if room > 0 && level[to] == usize::MAX {
                    level[to] = level[node] + 1;
                    queue.push_back(to);
                }
            }
        }
        level
    }

    /// Sends what fits along shortest paths until each has a full arc; the amount sent.
    fn block(&mut self, source: usize, sink: usize, level: &[usize]) -> i128 {
        let mut next = vec![0; self.out.len()];
        let mut path: Vec<usize> = Vec::new();
        let mut sent = 0;
        loop {
            let node = path.last().map_or(source, |&a| self.arcs[a].to);
            if node == sink {
                let room = path.iter().map(|&a| self.arcs[a].room).min().unwrap_or(0);
                for &a in &path {
                    self.arcs[a].room -= room;
                    self.arcs[a ^ 1].room += room;
                }
                sent += room;
                // Continue from the first arc now full.
                let full = path.iter().position(|&a| self.arcs[a].room == 0);
                path.truncate(full.unwrap_or(0));
                continue;
            }
            let step = self.out[node][next[node]..].iter().position(|&a| {
                self.arcs[a].room > 0 && level[self.arcs[a].to] == level[node].wrapping_add(1)
            });
            if let Some(k) = step {
                next[node] += k;
                path.push(self.out[node][next[node]]);
            } else {
                next[node] = self.out[node].len();
                // A dead end: leave it, and do not come back.
                let Some(a) = path.pop() else { return sent };
                next[self.arcs[a ^ 1].to] += 1;
            }
        }
    }
}
