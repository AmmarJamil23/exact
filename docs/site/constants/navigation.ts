export type NavPage = {
  route: string;
  path: string;
  source: string;
  description?: string;
  split?: boolean;
  sectionDescriptions?: Record<string, string>;
  hidden?: boolean;
  landing?: boolean;
};

export type NavTab = 'home' | 'learn' | 'reference';

export type NavSection = {
  title: string;
  tab: NavTab;
  card?: { title: string; description: string };
  pages: NavPage[];
};

export const sections: NavSection[] = [
  {
    title: 'Home',
    tab: 'home',
    pages: [
      {
        route: 'docs',
        path: '/docs',
        source: 'site/pages/home.md',
        landing: true,
        description: 'Build apps with Exact for the web, iOS and Android. Start with a working example, then add data, interactions and native features.',
      },
      {
        route: 'home',
        path: '/',
        source: 'site/pages/root.md',
        landing: true,
        description: 'Exact is an app framework from Expo for the web, iOS and Android.',
      },
    ],
  },
  {
    title: 'Get started',
    tab: 'home',
    pages: [
      {
        route: 'startHere',
        path: '/docs/start',
        source: 'site/pages/start.md',
        description: 'Build the Hello example from a fresh checkout and open the result in your browser.',
      },
      {
        route: 'startHereSite',
        path: '/docs/start-site',
        source: '@main/web/AUTHORING.md',
        description: 'Create pages, define routes and choose which parts of a website need JavaScript.',
      },
      {
        route: 'migration',
        path: '/docs/migrate',
        source: 'site/pages/migrate.md',
        description: 'Keep an existing app on Exact 2 while you try Exact 3 in a separate checkout.',
      },
    ],
  },
  {
    title: 'Learn',
    tab: 'learn',
    pages: [
      {
        route: 'contractForHumans',
        path: '/docs/learn/contract-for-humans',
        source: 'site/pages/contract.md',
        description: 'Connect a button to local state and test the counter in your browser.',
      },
      {
        route: 'webData',
        path: '/docs/learn/data',
        source: '@main/web/DATA.md',
        description: 'Connect a page to files, TypeScript, collections and network requests.',
      },
      {
        route: 'webInteractions',
        path: '/docs/learn/interactions',
        source: '@main/web/INTERACTIONS.md',
        description: 'Build interactive controls with events, state and browser navigation.',
      },
      {
        route: 'modules',
        path: '/docs/modules',
        source: '@main/modules/AUTHORING.md',
        description: 'Define an interface in Contract and implement it on each host.',
      },
      {
        route: 'typescript',
        path: '/docs/learn/typescript',
        source: 'site/pages/typescript.md',
        description: 'Call a TypeScript function from a Contract resource and display the result on a web page.',
      },
    ],
  },
  {
    title: 'Games',
    tab: 'learn',
    pages: [
      {
        route: 'game',
        path: '/docs/learn/games',
        source: '@main/game/GUIDE.md',
        description: 'Create a Rust game, simulate it one tick at a time and verify its behavior.',
      },
      {
        route: 'gameSpatial',
        path: '/docs/learn/games-3d',
        source: '@main/game/guide/SPATIAL.md',
        description: 'Build compound 3D physics bodies, light and cull a scene, pack meshes for delivery and check the pixels a game draws.',
      },
      {
        route: 'aseprite',
        path: '/docs/learn/aseprite',
        source: '@main/game/asset-bake/ASEPRITE.md',
        description: 'Turn an Aseprite sheet and its tags into simulation clips, with pivots, hitboxes and layered outfits.',
      },
      {
        route: 'playtest',
        path: '/docs/learn/playtest',
        source: '@main/game/playtest/README.md',
        description: 'Record playtest capsules, replay them and compare two runs to find where they first diverge.',
      },
    ],
  },
  {
    title: 'Examples',
    tab: 'learn',
    pages: [
      {
        route: 'notes',
        path: '/docs/examples/notes',
        source: '@main/apps/notes/README.md',
        description: 'Explore account-specific local storage and offline edits in the Notes app.',
      },
      {
        route: 'stocktake',
        path: '/docs/examples/stocktake',
        source: '@main/apps/stocktake/README.md',
        description: 'Run an inventory app that counts products using a camera or a product code.',
      },
      {
        route: 'frame',
        path: '/docs/examples/frame',
        source: '@main/apps/frame/README.md',
        description: 'Run a camera and color picker app whose own camera module has iOS, Android and Linux providers.',
      },
      {
        route: 'badge',
        path: '/docs/examples/badge',
        source: '@main/apps/badge/README.md',
        description: 'Crop an illustration into a round avatar with a third-party framework on iOS and a GTK provider on Linux.',
      },
    ],
  },
  {
    title: 'Delivery',
    tab: 'learn',
    pages: [
      {
        route: 'updates',
        path: '/docs/updates',
        source: '@main/toolchain/guides/app.md',
        description: 'Check an app, inspect a release plan and stage a signed mobile update.',
      },
      {
        route: 'store',
        path: '/docs/store',
        source: '@main/toolchain/guides/store.md',
        description: 'Prepare, sign and export iOS and Android packages for distribution.',
      },
    ],
  },
  {
    title: 'Reference',
    tab: 'reference',
    pages: [
      {
        route: 'commands',
        path: '/docs/reference/cli',
        source: '@main/cli/REFERENCE.md',
        description: 'Look up Exact commands, arguments, exit codes and JSON results.',
      },
      {
        route: 'diagnostics',
        path: '/docs/reference/diagnostics',
        source: '@main/diag/REFERENCE.md',
        description: 'Find an error by its diagnostic ID and compare failing and corrected examples.',
      },
      {
        route: 'elements',
        path: '/docs/reference/elements',
        source: '@main/web/ELEMENTS-AND-STYLES.md',
        description: 'Check the elements, attributes and styles the web compiler accepts.',
      },
      {
        route: 'webBuild',
        path: '/docs/reference/web',
        source: '@main/web/README.md',
        description: 'Inspect a static build, its output files and the checks the web compiler performs.',
      },
      {
        route: 'gameInput',
        path: '/docs/reference/game-input',
        source: '@main/web/GAME-INPUT.md',
        description: 'Tag a game input with an ID to retry a blocked send or to learn when the input is accepted.',
      },
    ],
  },
  {
    title: 'Site',
    tab: 'home',
    pages: [
      {
        route: 'components',
        path: '/dev-components',
        source: 'site/fixtures/components.md',
        hidden: true,
        description: 'Every component the site renders, for its tests.',
      },
    ],
  },

  {
    title: 'For AI agents',
    tab: 'home',
    pages: [
      {
        route: 'agents',
        path: '/docs/agents',
        source: 'site/pages/agents.md',
        description: 'Give your coding agent the Exact guides, examples and command reference.',
      },
    ],
  },
];

export const searchSuggestions: { title: string; routes: string[] }[] = [
  { title: 'Get started', routes: ['startHere', 'startHereSite', 'migration'] },
  { title: 'Learn', routes: ['contractForHumans', 'webData', 'modules', 'game'] },
  { title: 'Reference', routes: ['commands', 'diagnostics', 'elements'] },
];

export const headTitles: Record<string, string> = {
  '/docs/reference/cli': 'Exact command reference',
};

export const tabs: { id: NavTab; title: string; icon: string }[] = [
  { id: 'home', title: 'Home', icon: 'symbol:icon.home' },
  { id: 'learn', title: 'Learn', icon: 'symbol:icon.book' },
  { id: 'reference', title: 'Reference', icon: 'symbol:icon.file' },
];

// Curated cards for the home page's Explore the docs grid (and its Markdown).
export const homeCards: { route: string; path: string; title: string; description: string; icon: string }[] = [
  {
    route: 'startHere',
    path: '/docs/start',
    title: 'Run your first app',
    description: 'Build the Hello example from a fresh checkout and open the result in your browser.',
    icon: 'symbol:icon.home',
  },
  {
    route: 'startHereSite',
    path: '/docs/start-site',
    title: 'Build a website',
    description: 'Create pages, define routes and choose which parts of a website need JavaScript.',
    icon: 'symbol:icon.globe',
  },
  {
    route: 'contractForHumans',
    path: '/docs/learn/contract-for-humans',
    title: 'Learn Contract',
    description: 'Connect a button to local state and test the counter in your browser.',
    icon: 'symbol:icon.book',
  },
  {
    route: 'game',
    path: '/docs/learn/games',
    title: 'Write a game',
    description: 'Create a Rust game, simulate it one tick at a time and verify its behavior.',
    icon: 'symbol:icon.layers',
  },
  {
    route: 'modules',
    path: '/docs/modules',
    title: 'Build a module',
    description: 'Define an interface in Contract and implement it on each host.',
    icon: 'symbol:icon.package',
  },
  {
    route: 'commands',
    path: '/docs/reference/cli',
    title: 'CLI reference',
    description: 'Look up Exact commands, arguments, exit codes and JSON results.',
    icon: 'symbol:icon.file',
  },
];

export const agentRows: { title: string; detail: string; anchor: string }[] = [
  { title: 'Start prompt', detail: 'The one file to read first', anchor: 'start-prompt' },
  { title: 'Markdown pages', detail: 'Add .md to any page URL', anchor: 'markdown-pages' },
  { title: 'llms.txt', detail: 'Every page in one index', anchor: 'llmstxt' },
  { title: 'sitemap.md', detail: 'Pages with type and prerequisites', anchor: 'sitemapmd' },
  { title: 'Terminal lookups', detail: 'Command help and diagnostics', anchor: 'terminal-lookups' },
  { title: 'Feedback', detail: 'Record an issue locally', anchor: 'feedback' },
];
