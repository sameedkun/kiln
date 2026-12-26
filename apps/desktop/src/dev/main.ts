// The dev harness (dev.html, served by `npm run dev` only; never built): the real app's page
// in a plain browser, with Tauri's IPC answered by a fake kilnd. Edits reload live, so a UI
// change can be clicked and looked at before the real app is built.
//
//   http://localhost:1420/dev.html                 the user's third run: shopchan and its processes
//   http://localhost:1420/dev.html?scenario=fresh  nothing set up yet: onboarding opens
//   http://localhost:1420/dev.html?scenario=demo   made-up projects, for the README's screenshots
//   …&dns=on                                       names without the hosts file (ADR 0078) already on
//   …&web=stopped                                  the web server stopped (P4H-01)
//   …&page=site:shopchan.test                      opens on a page
//   …&page=site:shopchan.test&recording            its Queries tab has requests
//   …&page=migrate                                 moving databases in; &copying: a copy half way; &blank: no other server; &two: a second MySQL of Kiln's own; &redis, &mongo: a Redis or MongoDB of its own
//   …&update                                       a newer Kiln, PHP and MySQL are out
//   …&delay=2000                                   every read takes that long; &fail=sites.list: that one fails
//   …&page=services&own                            a service of the user's own; &own=wrong: and a file that can't be read
//   …&page=migrate:sites                           moving Herd's sites in; &herd=none: no Herd; &herd=slow: a long download
//   …#tray                                         the tray popup
//
// In the console, `kilnDev.world` is the fake daemon's state and `kilnDev.changed()` tells
// the page it changed.
import { mockIPC } from "@tauri-apps/api/mocks";
import { fakeDaemon } from "./fake";

const params = new URLSearchParams(location.search);
const scenario = params.get("scenario");
const daemon = fakeDaemon({ scenario: scenario === "fresh" || scenario === "demo" ? scenario : "shopchan", dns: params.get("dns") === "on", webStopped: params.get("web") === "stopped" });
mockIPC(daemon.handle, { shouldMockEvents: true });
daemon.attach();
(window as unknown as { kilnDev: unknown }).kilnDev = daemon;

// After the mock: `inApp` is read when api.ts loads.
await import("../app/main");
