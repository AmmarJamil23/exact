// Both suites import the same shared.js instance when they run in one Bun process.
import { mock } from 'bun:test';
import { treeWatch } from '../web/navigation/watch.js';
import { viewParent } from '../web/navigation/lists.js';
import { visitOf, selectorOf, selectIn, siblingRoutesOf } from '../web/navigation/routes.js';

export const navMock = {
  shownStacks: () => new Map(),
  holdRoutes: () => () => {},
  navTabsOf: () => [],
  panelsOf: () => [],
  navigationRoots: () => [],
  reducedMotion: {
    matches: false,
    listeners: [],
    addEventListener(type, fn) { if (type === 'change') this.listeners.push(fn); },
  },
  style: { textContent: '' },
  afterCommit: null,
};

mock.module('./navigation.js', () => ({
  shownStacks: root => navMock.shownStacks(root),
  holdRoutes: (...args) => navMock.holdRoutes(...args),
  navTabsOf: nav => navMock.navTabsOf(nav),
  panelsOf: nav => navMock.panelsOf(nav),
  navigationRoots: root => navMock.navigationRoots(root),
  visitOf,
  selectorOf,
  selectIn,
  viewParent,
  treeWatch,
  siblingRoutesOf,
  inertAncestor: () => false,
}));
