//! The vault's graph for Android: the files the vault answers with, beside the layout that places
//! them. Kotlin steps it off the main thread and draws it.

use std::sync::Mutex;

use accent_core::graph::layout::{Layout, Spread};
use accent_core::graph::model::{self, Graph, Paint};
use accent_core::graph::{Part, Shown};

use crate::ffi::error::Answer;
use crate::ffi::vault::Vault;

/// What a node is painted in ([`Paint`]).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum GraphPaint {
    Ink,
    /// One of the five hues after the accent, 1 to 5.
    Lane {
        hue: u8,
    },
    Faint,
    Ghost,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GraphNode {
    /// The file's path in the vault, or the one a note not written yet would get.
    pub key: String,
    pub paint: GraphPaint,
    /// In the units of the places.
    pub radius: f32,
}

/// The files shown and what joins them. The numbers cross as little-endian bytes, which UniFFI
/// copies in one piece where it would hand over a list of numbers one at a time.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GraphShape {
    pub nodes: Vec<GraphNode>,
    /// Two `u32` a link, the nodes it joins.
    pub links: Vec<u8>,
    /// Two `f32` a node, x and y.
    pub places: Vec<u8>,
}

/// One graph on screen, which keeps its places for as long as it is held.
#[derive(uniffi::Object)]
pub struct GraphSession(Mutex<State>);

struct State {
    graph: Graph,
    force: Layout,
}

#[uniffi::export]
impl GraphSession {
    #[uniffi::constructor]
    #[expect(clippy::new_without_default, reason = "UniFFI exports constructors")]
    pub fn new() -> Self {
        let mut force = Layout::new();
        force.set_spread(Spread::default());
        GraphSession(Mutex::new(State {
            graph: Graph::default(),
            force,
        }))
    }

    /// Ask `vault` for the files linked with `roots`, or for its whole graph without any, and
    /// show them, a file shown before keeping its place. `None` where nothing has changed, which
    /// leaves a settled graph settled. `unwritten` shows the notes links name that are not there.
    pub fn show(
        &self,
        vault: &Vault,
        roots: Vec<String>,
        unwritten: bool,
    ) -> Answer<Option<GraphShape>> {
        let shown = Shown {
            unresolved: unwritten,
            ..Shown::default()
        };
        let part = match roots.is_empty() {
            true => vault.inner.graph_all(shown)?,
            false => vault.inner.graph_around(&roots, shown)?,
        };
        Ok(self.state().take(&part, roots.last().map(String::as_str)))
    }

    /// Move every node once and return their places, as [`GraphShape::places`] holds them, or
    /// `None` once the graph has settled.
    pub fn step(&self) -> Option<Vec<u8>> {
        let mut state = self.state();
        if state.force.settled() || state.graph.nodes.is_empty() {
            return None;
        }
        state.force.step();
        Some(state.places())
    }
}

impl GraphSession {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    /// `part` in place of what is shown, what is new in it beside the file `near`.
    fn take(&mut self, part: &Part, near: Option<&str>) -> Option<GraphShape> {
        let changes = self.graph.changes(part, near);
        let before = sorted(&self.graph.links);
        self.graph.apply(&changes);
        // The links are compared as a set, an index read again giving them in another order.
        if changes.is_empty() && before == sorted(&self.graph.links) {
            return None;
        }
        for &i in &changes.removed {
            self.force.remove(i);
        }
        for &(_, near) in &changes.added {
            self.force.add(near);
        }
        self.force.set_links(&self.graph.links);
        let nodes = (self.graph.nodes.iter().zip(&self.graph.adjacency))
            .map(|(node, near)| GraphNode {
                key: node.key.clone(),
                paint: match model::paint_of(node.kind) {
                    Paint::Ink => GraphPaint::Ink,
                    Paint::Lane(hue) => GraphPaint::Lane { hue: hue as u8 },
                    // No tag is asked for yet.
                    Paint::Faint | Paint::Tag => GraphPaint::Faint,
                    Paint::Ghost => GraphPaint::Ghost,
                },
                radius: model::radius(near.len()),
            })
            .collect();
        let links = (self.graph.links.iter())
            .flat_map(|&(a, b)| [a as u32, b as u32])
            .flat_map(u32::to_le_bytes)
            .collect();
        Some(GraphShape {
            nodes,
            links,
            places: self.places(),
        })
    }

    fn places(&self) -> Vec<u8> {
        (self.force.positions().iter().flatten())
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }
}

fn sorted(links: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut links = links.to_vec();
    links.sort_unstable();
    links
}

#[cfg(test)]
mod tests {
    use super::*;
    use accent_core::graph::{Edge, EdgeKind, Node, NodeKind};

    fn part(files: &[&str], links: &[(u32, u32)]) -> Part {
        Part {
            nodes: (files.iter())
                .map(|key| Node {
                    key: key.to_string(),
                    kind: NodeKind::File(None),
                })
                .collect(),
            edges: (links.iter())
                .map(|&(from, to)| Edge {
                    from,
                    to,
                    kind: EdgeKind::Link,
                })
                .collect(),
        }
    }

    /// Step `session` until it has settled, and its places then.
    fn settle(session: &GraphSession) -> Vec<u8> {
        std::iter::from_fn(|| session.step()).last().unwrap()
    }

    #[test]
    fn a_settled_graph_moves_only_for_a_change() {
        let session = GraphSession::new();
        let take = |part: &Part| session.state().take(part, None);
        let files = ["a.md", "b.md", "c.md"];
        assert_eq!(
            take(&part(&files, &[(0, 1), (1, 2)])).unwrap().links.len(),
            16
        );
        let settled = settle(&session);

        assert_eq!(take(&part(&files, &[(2, 1), (0, 1)])), None);
        assert_eq!(session.step(), None, "the same links in another order");

        let joined = take(&part(&files, &[(0, 1), (1, 2), (0, 2)])).unwrap();
        assert_eq!(joined.places, settled, "a new link moves nothing at once");
        let settled = settle(&session);

        let more = part(&["a.md", "b.md", "c.md", "d.md"], &[(0, 1), (2, 3)]);
        let shape = take(&more).unwrap();
        assert_eq!(shape.places[..settled.len()], settled, "places are kept");
        assert_eq!(shape.nodes[3].key, "d.md");
        assert!(session.step().is_some());
    }

    #[test]
    fn a_graph_of_nothing_has_settled() {
        let session = GraphSession::new();
        assert_eq!(session.state().take(&Part::default(), None), None);
        assert_eq!(session.step(), None);
    }
}
