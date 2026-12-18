// The site's public origin, such as "https://docs.example.com": the sitemap, canonical links and JSON-LD URLs
// are absolute, so they are written only when it is set. SITE_ORIGIN overrides it for one build.
const ORIGIN = 'https://exact.expo.dev';

export const site = {
  origin: (process.env.SITE_ORIGIN ?? ORIGIN).replace(/\/+$/, ''),
  name: 'Exact Docs',
  rootSiteName: 'exact.expo.dev',
  docsSiteName: 'Exact Documentation',
  homeTitle: 'Exact: agent-native, all-platform framework by Expo - Exact Docs',
  locale: 'en_US',
  twitterSite: '@expo',
  shareImage: '/assets/exact-og-image.png',
  description:
    'Exact is an agent-native, all-platform app framework from Expo. Build fast, native apps for the web, iOS, macOS, Android, Linux, and more.',
  keywords: 'agent-native app framework, all-platform app framework, Expo Exact, Rust',
  webmcpOriginTrialToken:
    'AnQxrs1KnhL72eAzKvIlV9rJj1DUyVLko9tec3HGfVEmUzoZqie+drTHKDnxJwL+ixq76fA5uXLWg5CDo80bsAsAAABOeyJvcmlnaW4iOiJodHRwczovL2V4YWN0LmV4cG8uZGV2OjQ0MyIsImZlYXR1cmUiOiJXZWJNQ1AiLCJleHBpcnkiOjE4MDYzNjQ4MDB9',
};

export const ogSiteName = (path: string) =>
  path === '/docs' || path.startsWith('/docs/') ? site.docsSiteName : site.rootSiteName;

export const ogTitle = (path: string, headTitle: string) =>
  path === '/' ? site.rootSiteName : headTitle;
