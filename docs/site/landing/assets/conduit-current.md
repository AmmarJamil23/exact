# Current Exact Conduit measurements

Measured December 17, 2026. All 66 measured samples and 8 warmups completed without browser, HTTP or readiness failures. These results describe a migrated Conduit app built with the current Exact web compiler. They do not reproduce the initial eleven-framework comparison on the landing page.

[Raw samples, environment and source hashes](conduit-current.json)

| Metric                                       |        Median |             Range | Samples |
| -------------------------------------------- | ------------: | ----------------: | ------: |
| Home LCP                                     |         76 ms |          64–76 ms |      15 |
| Article LCP                                  |        168 ms |        164–176 ms |      15 |
| Home CLS                                     |      0.066842 | 0.066842–0.066842 |      15 |
| Favourite confirmed update, observed         |       81.5 ms |      80.8–82.5 ms |      15 |
| Open article, observed                       |       82.0 ms |      80.8–98.3 ms |      15 |
| JS heap after ten route transitions, post-GC |      3.698 MB |    3.697–3.698 MB |       5 |
| Response bodies, recompressed with Brotli 11 | 111,983 bytes |                 — |       1 |
| Decoded JavaScript, inline and external      | 515,512 bytes |                 — |       1 |
| HTTP requests, including preflights          |            12 |                 — |       1 |

MB means 1,000,000 bytes. The byte and request rows come from one separate cold-home capture; they are not repeated timing medians. JavaScript comprises 491,777 inline bytes and 23,735 external bytes.

## Environment and procedure

Apple M4 Pro, 14 logical CPUs, 48 GiB memory, macOS 26.6.2, Chrome 159.0.8154.108, headless, 1440 × 900 viewport, device scale 1. The run lasted 32 seconds. One-minute system load was 3.88 at the start and 5.33 at the end. The process used application scheduling policy on a shared desktop; this was not an isolated performance lab.

The API supplied 20 articles per feed page, 200 total articles, 20 paragraphs per article and 10 comments. GET responses and favourite writes had a 40 ms delay. The browser was signed in as a fixture user. All traffic stayed on loopback, with no CPU or network throttling.

Each trial reset favourite state and used a fresh browser context with its HTTP cache disabled and service workers blocked. Two warmups preceded 15 interleaved trials of each load and interaction. Home readiness required all 20 previews, loaded tags and authenticated navigation. Article readiness required the body and tenth comment. Visible images and fonts had to finish loading.

LCP is the final browser entry after content readiness and four stable post-render task turns. Its timestamp is unchanged by the observation wait. CLS uses the maximum unexpected-shift session window, with gaps below one second and duration below five seconds. Both describe this bounded page-load observation, not a full browsing session.

Interaction time starts at a trusted pointerdown and ends after the expected content changes and two animation-frame callbacks. Favourite waits for the server-confirmed count to change from 3 to 4. Article navigation waits for the body and comments. These are observation bounds, not compositor presentation timings or INP measurements.

Each heap trial loads home, then follows five article/home cycles for ten route transitions through the same article. It forces garbage collection before reading the JavaScript isolate heap. It does not measure total browser memory, ten distinct articles or leak growth.

The byte capture recompresses each fetched response body independently with Brotli quality 11, including duplicate responses, and excludes headers. The server itself sends gzip, so this total is a computed compression result, not wire bytes. Decoded JavaScript includes executable inline scripts and fetched modules; JSON data and import maps are excluded. CDP request events include CORS preflights and redirect hops.

## Source and scope

The repository checkout was [69dc90b](https://github.com/expo/exact/commit/69dc90b8e57ea441b170fff56c67d088e5e31e00). Its compiler and runtime sources match [cb6896b](https://github.com/expo/exact/commit/cb6896b0f06dd1d21b8fd8db14120d101a0b1ab8); the intervening changes affect the website.

The Conduit app was recovered from the public [apps/realworld source at a3c3170](https://github.com/expo/exact/tree/a3c3170bc5fadf910d883e1959493c0b7d20b15f/apps/realworld) and migrated temporarily to the current compiler. The port uses canonical Contract syntax, session-scoped app sources, client rendering, active-route mounting and the current Markdown reader. Page size changed from 10 to 20. Favourites update after the API response because the retired optimistic overlay hook is unavailable. No compiler or runtime source was changed for this run.

The deterministic API comes from the public, MIT-licensed [Conduit fixture at 00dc2c8](https://github.com/marionettejs/marionette-realworld-example-app/blob/00dc2c8e469f3d62470b1a63a66ff9892eb3fdff/benchmarks/realworld/server.mjs), extended with a signed-in fixture user, resettable favourites and a static server for Exact. The app passed browser checks for feed loading, full article content, comments, navigation, favourite updates and pagination. Other write flows were not exercised.

The original comparison does not include its environment, harness, versions or raw samples. Its Exact figures—56 ms home LCP, 40 ms article LCP and 90 KB Brotli page size—remain unverified. The other ten frameworks were not rerun. These new measurements use different app behavior and metric definitions, so they must not replace one row in the historical ranking or establish a speedup or regression against it.
