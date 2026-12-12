use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::{Node, SemanticRelative, SemanticScope, SemanticSelector, Step};

/// Positions are always indices in the provider's array. The extra root at
/// `nodes.len()` contains every node, but can never match a selector.
pub(super) struct Tree<'a> {
    pub nodes: Vec<Node<'a>>,
    parent: Vec<usize>,
    leaves_first: Vec<usize>,
}

impl<'a> Tree<'a> {
    pub fn parse(values: &'a [Value]) -> Result<Self> {
        let root = values.len();
        let mut nodes = Vec::with_capacity(root);
        let mut ids = HashMap::with_capacity(root);
        for value in values {
            let node = Node::parse(value)?;
            ensure!(
                node.role.is_some_and(|role| !role.is_empty()),
                "semantic discovery requires a role on every node"
            );
            ensure!(
                ids.insert(node.id, nodes.len()).is_none(),
                "ambiguous semantic snapshot: duplicate control ID"
            );
            nodes.push(node);
        }

        let mut parent = Vec::with_capacity(root);
        let mut children = vec![0usize; root + 1];
        for node in &nodes {
            let position = match node.parent {
                Some(id) => *ids
                    .get(id)
                    .context("invalid semantic snapshot: missing parent")?,
                None => root,
            };
            parent.push(position);
            children[position] += 1;
        }
        // Remove leaves first. This catches cycles without recursion even for
        // deeply nested providers, and gives both traversal orders for filters.
        let mut leaves_first = Vec::with_capacity(root);
        leaves_first.extend((0..root).filter(|&i| children[i] == 0));
        let mut next = 0;
        while next < leaves_first.len() {
            let p = parent[leaves_first[next]];
            children[p] -= 1;
            if p != root && children[p] == 0 {
                leaves_first.push(p);
            }
            next += 1;
        }
        ensure!(
            leaves_first.len() == root,
            "invalid semantic snapshot: parent cycle"
        );
        Ok(Self {
            nodes,
            parent,
            leaves_first,
        })
    }

    pub fn select(&self, selector: &SemanticSelector) -> Result<Vec<usize>> {
        let mut roots = [Some(self.nodes.len())];
        self.resolve_scopes(&mut roots, &selector.within)?;
        let mut matches = self.candidates(&roots, selector.step())?;
        if selector.last || selector.index.is_some() {
            let selected = if selector.last {
                matches.last().copied()
            } else {
                matches
                    .get(selector.index.unwrap_or_default() as usize)
                    .copied()
            };
            matches.clear();
            matches.extend(selected);
        }
        Ok(matches)
    }

    /// Search the union of the requested subtrees once. Keep provider order,
    /// not traversal order, for indexing and for collection results.
    fn candidates(&self, roots: &[Option<usize>], step: Step<'_>) -> Result<Vec<usize>> {
        let mut matches: Vec<_> = if roots == [Some(self.nodes.len())] {
            (0..self.nodes.len())
                .filter(|&i| self.nodes[i].matches(step))
                .collect()
        } else {
            let mut inside = vec![false; self.nodes.len() + 1];
            for &root in roots.iter().flatten() {
                inside[root] = true;
            }
            // Test the parent, not the node: a candidate is not its own descendant.
            for &i in self.leaves_first.iter().rev() {
                inside[i] = inside[i] || inside[self.parent[i]];
            }
            (0..self.nodes.len())
                .filter(|&i| inside[self.parent[i]] && self.nodes[i].matches(step))
                .collect()
        };
        for (relative, required) in [(step.has, true), (step.has_not, false)] {
            if let Some(relative) = relative
                && !matches.is_empty()
            {
                self.filter(&mut matches, relative, required)?;
            }
        }
        Ok(matches)
    }

    fn filter(
        &self,
        candidates: &mut Vec<usize>,
        relative: &SemanticRelative,
        required: bool,
    ) -> Result<()> {
        let mut roots: Vec<_> = candidates.iter().copied().map(Some).collect();
        let step = match relative {
            SemanticRelative::Control { control } => Step {
                control: Some(control),
                ..Step::default()
            },
            SemanticRelative::Selector(selector) => {
                self.resolve_scopes(&mut roots, &selector.within)?;
                selector.step()
            }
        };
        // Count strict descendants bottom-up, including when candidates nest.
        // Existence of nth means at least n+1 matches. Last needs only one.
        let mut counts = vec![0usize; self.nodes.len() + 1];
        for i in self.candidates(&roots, step)? {
            counts[self.parent[i]] += 1;
        }
        for &i in &self.leaves_first {
            let count = counts[i];
            counts[self.parent[i]] += count;
        }
        let index = step.index.unwrap_or(0) as usize;
        let mut keep = roots
            .into_iter()
            .map(|root| root.is_some_and(|i| counts[i] > index) == required);
        candidates.retain(|_| keep.next().expect("one scope per candidate"));
        Ok(())
    }

    /// Each outer candidate has its own scope chain. An absent step stays
    /// absent; an unpositioned step cannot choose between two ancestors.
    fn resolve_scopes(&self, roots: &mut [Option<usize>], scopes: &[SemanticScope]) -> Result<()> {
        for scope in scopes {
            let matches = self.candidates(roots, scope.step())?;
            if let [root] = roots {
                *root = if scope.last {
                    matches.last().copied()
                } else if let Some(index) = scope.index {
                    matches.get(index as usize).copied()
                } else {
                    ensure!(
                        matches.len() <= 1,
                        "ambiguous semantic scope: narrow the scope or specify a position"
                    );
                    matches.first().copied()
                };
                if root.is_none() {
                    break;
                }
                continue;
            }
            let selected = self.relative_scopes(scope, matches);
            for root in roots.iter_mut() {
                if let Some(i) = *root {
                    let (choice, count) = selected[i];
                    ensure!(
                        scope.last || scope.index.is_some() || count <= 1,
                        "ambiguous semantic scope: narrow the scope or specify a position"
                    );
                    *root = choice;
                }
            }
        }
        Ok(())
    }

    // Several roots may contain the same match. Compute first, last and
    // uniqueness bottom-up rather than walking every subtree from each root.
    fn relative_scopes(
        &self,
        scope: &SemanticScope,
        matches: Vec<usize>,
    ) -> Vec<(Option<usize>, usize)> {
        let mut selected = vec![(None, 0); self.nodes.len() + 1];
        if let Some(index) = scope.index.filter(|&i| i != 0) {
            // A nonzero rank depends on provider order, not traversal order.
            if (index as usize) < matches.len() {
                for position in matches {
                    let mut ancestor = self.parent[position];
                    while ancestor < self.nodes.len() {
                        let (choice, count) = &mut selected[ancestor];
                        if *count == index as usize {
                            *choice = Some(position);
                        }
                        *count += 1;
                        ancestor = self.parent[ancestor];
                    }
                }
            }
            return selected;
        }
        let record = |(choice, total): &mut (Option<usize>, usize), position, count| {
            if choice.is_none_or(|previous| {
                if scope.last {
                    position > previous
                } else {
                    position < previous
                }
            }) {
                *choice = Some(position);
            }
            *total += count;
        };
        for i in matches {
            record(&mut selected[self.parent[i]], i, 1);
        }
        for &i in &self.leaves_first {
            if let (Some(position), count) = selected[i] {
                record(&mut selected[self.parent[i]], position, count);
            }
        }
        selected
    }
}
