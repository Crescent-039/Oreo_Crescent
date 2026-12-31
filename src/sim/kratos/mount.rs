//! Reverse edge for combat readers. The attachment clock owns the child.
//! No scans through unrelated effects or recursive receiver redirection.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Mount {
    parent: u64,
    serial: u64,
    effect: usize,
    redirect: bool,
    share: i32,
    kill_parent: bool,
}

impl Mount {
    pub(super) fn bind(c: Command, e: &Effect) -> Option<Self> {
        e.args[6..=12].iter().any(|v| *v != 0).then(|| Self {
            parent: c.id,
            serial: c.serial,
            effect: c.effect,
            redirect: e.args[8] != 0,
            share: e.args[9],
            kill_parent: e.args[10] != 0,
        })
    }

    pub(super) fn matches(&self, c: Command) -> bool {
        (self.parent, self.serial, self.effect) == (c.id, c.serial, c.effect)
    }

    pub(crate) fn damage(
        &self,
        entities: &crate::sim::entity_store::EntityStore,
        raw: i32,
    ) -> Option<(u64, i32)> {
        if self.share == 0 || raw <= 0 || !entities.get(self.parent)?.is_live_on_map() {
            return None;
        }
        let amount = (i64::from(raw) * i64::from(self.share) / i64::from(ONE)) as i32;
        (amount > 0).then_some((self.parent, amount))
    }
}

pub(crate) fn proxy(
    entities: &crate::sim::entity_store::EntityStore,
    actor: u64,
    target: TargetKind,
) -> TargetKind {
    let TargetKind::Entity(mut id) = target else {
        return target;
    };
    for _ in 0..MAX_DEPTH {
        let Some(child) = entities.get(id).filter(|e| e.is_live_on_map()) else {
            break;
        };
        let Some(link) = child.mount_link() else {
            break;
        };
        if !link.redirect
            || link.parent == actor
            || !entities
                .get(link.parent)
                .is_some_and(GameEntity::is_live_on_map)
        {
            break;
        }
        id = link.parent;
    }
    TargetKind::Entity(id)
}

impl Manager {
    pub(super) fn child_died(&mut self, sim: Inputs<'_>, unit: Subject) {
        let Some(link) = sim.entities().get(unit.id).and_then(GameEntity::mount_link) else {
            return;
        };
        if !link.kill_parent {
            return;
        }
        let Some(parent) = sim.entities().get(link.parent).filter(|u| u.is_alive()) else {
            return;
        };
        let Some(item) = self.holders.get_mut(&link.parent).and_then(|h| {
            h.effects
                .iter_mut()
                .find(|a| a.serial == link.serial && a.active && !a.discard)
        }) else {
            return;
        };
        let Some(clock) = item
            .clocks
            .get_mut(link.effect)
            .filter(|c| c.child == unit.id)
        else {
            return;
        };
        // Consume the child once, suppress replacement while the kill is queued.
        clock.child = 0;
        item.discard = true;
        self.releases.push_back(Command {
            id: link.parent,
            owner: parent.owner(),
            cell: (parent.position.rx(), parent.position.ry()),
            target: None,
            source: unit.id,
            initial: unit.id,
            serial: item.serial,
            definition: item.definition,
            effect: link.effect,
            operation: op::REMOVE,
            values: [0; 10],
            frame: unit.frame,
            age: 0,
            child: 0,
            previous: None,
            depth: 0,
        });
    }
}
