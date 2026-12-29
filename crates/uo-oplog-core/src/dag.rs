//! Pure Timeline DAG supporting `--replay`, `--at-tick`, `--rewind-to`, and branching.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DagError {
    DuplicateId,
    MissingParent,
    SelfParent,
    NonMonotonicTick,
    CycleDetected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineNode {
    pub id: u64,
    pub parent_id: Option<u64>,
    pub tick: u64,
    pub branch_id: u32,
    pub state_hash: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineDag {
    nodes: Vec<TimelineNode>,
}

impl TimelineDag {
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn nodes(&self) -> &[TimelineNode] {
        &self.nodes
    }

    pub fn get(&self, id: u64) -> Option<TimelineNode> {
        self.nodes.iter().copied().find(|n| n.id == id)
    }

    /// Appends a node onto an existing lineage (or root when `parent_id` is `None`).
    pub fn append(
        &mut self,
        id: u64,
        parent_id: Option<u64>,
        tick: u64,
        branch_id: u32,
        state_hash: u64,
    ) -> Result<(), DagError> {
        if self.get(id).is_some() {
            return Err(DagError::DuplicateId);
        }
        if let Some(pid) = parent_id {
            if pid == id {
                return Err(DagError::SelfParent);
            }
            let parent = self.get(pid).ok_or(DagError::MissingParent)?;
            if tick < parent.tick {
                return Err(DagError::NonMonotonicTick);
            }
        }

        self.nodes.push(TimelineNode {
            id,
            parent_id,
            tick,
            branch_id,
            state_hash,
        });
        Ok(())
    }

    /// Forks a new timeline branch from `parent_id` with a new `branch_id`.
    pub fn fork_branch(
        &mut self,
        id: u64,
        parent_id: u64,
        tick: u64,
        new_branch_id: u32,
        state_hash: u64,
    ) -> Result<(), DagError> {
        self.append(id, Some(parent_id), tick, new_branch_id, state_hash)
    }

    /// Returns `true` iff `candidate_id` lies on the ancestor chain of `head_id` (inclusive).
    pub fn is_ancestor(&self, candidate_id: u64, head_id: u64) -> bool {
        let mut cursor = self.get(head_id);
        let mut steps = 0usize;
        while let Some(node) = cursor {
            if node.id == candidate_id {
                return true;
            }
            steps += 1;
            if steps > self.nodes.len() {
                return false;
            }
            cursor = node.parent_id.and_then(|pid| self.get(pid));
        }
        false
    }

    /// Resolves `--rewind-to` / `--at-tick`: walks strictly along the ancestor chain of
    /// `head_id` and returns the most recent ancestor with `node.tick <= target_tick`.
    pub fn rewind_to(&self, head_id: u64, target_tick: u64) -> Option<TimelineNode> {
        let mut cursor = self.get(head_id);
        let mut steps = 0usize;
        while let Some(node) = cursor {
            if node.tick <= target_tick {
                return Some(node);
            }
            steps += 1;
            if steps > self.nodes.len() {
                return None;
            }
            cursor = node.parent_id.and_then(|pid| self.get(pid));
        }
        None
    }

    /// Checks acyclicity, parent existence, and tick monotonicity across every node.
    pub fn validate_invariants(&self) -> Result<(), DagError> {
        let limit = self.nodes.len();
        for node in &self.nodes {
            let mut cursor = *node;
            let mut steps = 0usize;
            while let Some(pid) = cursor.parent_id {
                if pid == cursor.id {
                    return Err(DagError::SelfParent);
                }
                let parent = self.get(pid).ok_or(DagError::MissingParent)?;
                if cursor.tick < parent.tick {
                    return Err(DagError::NonMonotonicTick);
                }
                steps += 1;
                if steps > limit {
                    return Err(DagError::CycleDetected);
                }
                cursor = parent;
            }
        }
        Ok(())
    }
}
