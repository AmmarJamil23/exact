//! A window row's render collects reads and panel facts within its remaining byte budget.
use super::*;

struct WindowReads<'a> {
    row_enclosing: &'a Cell<bool>,
    facts: Option<Rc<crate::tabs::Facts>>,
    left: usize,
    region: u32,
    style: Option<RowStyle>,
}

impl exact_core_regions::template::Sole for WindowReads<'_> {
    fn tracks_owned(&self) -> bool {
        true
    }

    fn row_style(&mut self, region: u32) -> Option<&mut Option<RowStyle>> {
        (self.region == region).then_some(&mut self.style)
    }

    fn entered_fill(&self) {
        // A fill can read a captured item directly from its caller's context.
        self.row_enclosing.set(true);
    }

    fn collects_panel_facts(&self) -> bool {
        true
    }

    fn panel_facts(&mut self, facts: Box<dyn Any>) {
        self.facts = Some(Rc::new(*facts.downcast().expect("window row panel facts")));
    }

    fn selects_panels(&self) -> bool {
        false
    }

    fn charge_outer(&mut self, _: &Plan, bytes: usize) -> Result<(), Trap> {
        self.left = self
            .left
            .checked_sub(bytes)
            .ok_or_else(|| Trap::ValueTooLarge { pc: 0 }.at(ReadSite::Region(self.region)))?;
        Ok(())
    }

    fn release_outer(&mut self, bytes: usize) {
        self.left = self.left.saturating_add(bytes);
    }

    fn render(
        &mut self,
        _: &exact_core_regions::template::Forest,
        _: SoleSite,
        _: &Plan,
        _: &mut dyn Scope,
        _: &LocalWrites<Value>,
        _: &mut Instances<Value>,
    ) -> Result<(Vec<Node<Value>>, usize), Trap> {
        unreachable!("window reads keep no nested region")
    }
}

impl RowFacts {
    // A style that owns every read already keeps the full subscription set.
    pub(super) fn reads(&self) -> &BTreeSet<usize> {
        match &self.style {
            Some((_, style)) if self.reads.is_empty() => &style.reads,
            _ => &self.reads,
        }
    }

    pub(super) fn changed(
        &self,
        list: &List,
        index: usize,
        p: &Plan,
        scope: &mut dyn Scope,
        scratch: &mut exact_core_eval::Scratch,
        changed: &BTreeSet<usize>,
    ) -> bool {
        let Some((only, style)) = &self.style else {
            return !self.reads.is_disjoint(changed);
        };
        let mut dirty = self.reads().intersection(changed);
        let Some(&cell) = dirty.next() else {
            return false;
        };
        (*only != usize::MAX && (*only != cell || dirty.next().is_some()))
            || !style.unchanged(p, scope, scratch, &list.site, &list.row(index).item, index)
    }
}

impl List {
    pub(super) fn render(
        &self,
        child: Child,
        program: &rows::Program<'_>,
        p: &Plan,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        live: &mut Instances<Value>,
        left: usize,
    ) -> Result<RenderedChild, Trap> {
        let mut window = WindowReads {
            row_enclosing: &self.row_enclosing,
            facts: None,
            left,
            region: self.site.region,
            style: None,
        };
        let (children, mut reads, bytes) = match child {
            Child::Space(..) => (vec![], Default::default(), 0),
            Child::Row(i) => {
                let mut render = |scope: &mut dyn Scope| {
                    (program.links.occurrence)(
                        program.program,
                        p,
                        self.site.region,
                        &self.site.path,
                        &self.site.context,
                        scope,
                        previous,
                        writes,
                        live,
                        self.row(i),
                        i,
                        &mut Some(&mut window),
                    )
                };
                // A measurement can outlive its mounted row. Remember enclosing reads
                // on the staged list even after the reading row leaves the window.
                let result = if !self.site.frames.is_empty() && !self.row_enclosing.get() {
                    window_inputs(
                        &self.site.context,
                        scope,
                        &|read| match read {
                            WindowRead::Prop(id) => {
                                if self.site.context.component_prop(id).is_none()
                                    && !self.site.literal_argument(p, id)
                                {
                                    self.row_enclosing.set(true);
                                }
                            }
                            WindowRead::Enclosing => self.row_enclosing.set(true),
                        },
                        render,
                    )
                } else {
                    render(scope)
                };
                if let Some(style) = &window.style {
                    scope.reads().unwrap().extend(&style.reads);
                }
                let mut r = result?;
                if let Some(theme) = program.theme {
                    (theme.rows)(p, &mut r.nodes)
                }
                (r.nodes, r.reads, r.bytes)
            }
        };
        // Only inputs read exclusively by captured checks can bypass the subtree.
        let style = window.style.and_then(|style| {
            let cell = if reads.is_empty() {
                match style.reads.len() {
                    0 => None,
                    1 => style.reads.iter().next().copied(),
                    _ => Some(usize::MAX),
                }
            } else {
                let cell = style.reads.difference(&reads).next().copied();
                reads.extend(&style.reads);
                cell
            };
            cell.map(|cell| (cell, Rc::new(style)))
        });
        Ok(RenderedChild {
            node: nodes::view(self, child, children),
            facts: RowFacts {
                style,
                reads,
                bytes,
                panels: window.facts,
            },
        })
    }
}
