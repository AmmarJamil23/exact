// A guest app's logic (LLP 1217 G1): the next prime after a number, with no grants
function nextPrime(n: number): number {
  for (let candidate = Math.floor(n) + 1; ; candidate++) {
    let prime = candidate > 1;
    for (let d = 2; d * d <= candidate; d++) {
      if (candidate % d === 0) { prime = false; break; }
    }
    if (prime) return candidate;
  }
}

function answer(source: string, args: unknown[]): unknown {
  if (source === "nextPrime") return { value: nextPrime(args[0] as number) };
  throw new Error("unknown source " + source);
}

(globalThis as any).exact = { abi: 1, appId: "test.guest", grants: "", answer };
