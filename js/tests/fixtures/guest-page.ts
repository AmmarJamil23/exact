// A page's fetch capability for its guest apps (LLP 1217 D2): it reads the whole request it is handed and
// answers it here, without the network
function answer(source: string): unknown {
  throw new Error("unknown source " + source);
}

const tools = {
  guestFetch(args: { request: { method: string; url: string; headers: [string, string][] }; guest: { key: string } }) {
    const mark = args.request.headers.find(([name]) => name === "x-guest")?.[1];
    return {
      status: 200,
      headers: { "content-type": "text/plain" },
      body: `${args.request.method} ${args.request.url} x-guest=${mark} for ${args.guest.key}`,
    };
  },
};

(globalThis as any).exact = { abi: 1, appId: "test.guest-page", grants: "", answer, tools };
