import type { ReportFrame } from 'local/reporter';

// keep only code locations. stack headers, directories, origins and query strings can contain data.
function framesOf(error: unknown): ReportFrame[] {
  if (!(error instanceof Error) || typeof error.stack !== 'string') return [];
  const locations: ReportFrame[] = [];
  for (const line of error.stack.slice(0, 16384).split('\n', 64)) {
    const text = line.trim();
    const v8 = text.startsWith('at ');
    const entry = v8 ? text.slice(3) : text;
    const split = v8 ? entry.indexOf(' (') : entry.indexOf('@');
    if (!v8 && split < 0) continue;
    const name = split < 0 ? '' : entry.slice(0, split);
    const location = split < 0 ? entry : entry.slice(split + (v8 ? 2 : 1));
    const position = /:(\d{1,9}):(\d{1,9})\)?$/.exec(location);
    if (!position) continue;
    const path = location.slice(0, position.index).split(/[?#]/, 1)[0];
    const file = path.slice(Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1);
    if (!/^[\w.$-]{1,128}\.[cm]?[jt]sx?$/.test(file)) continue;
    const functionName = /^(async )?[\w.$<>-]{1,128}$/.test(name) ? name : '';
    locations.push({ file, functionName, line: Number(position[1]), column: Number(position[2]) });
    if (locations.length === 32) break;
  }
  return locations.reverse();
}

// report before exact converts a thrown error into a failed mutation or resource.
export async function withErrorReporting<T>(
  operation: () => T | Promise<T>,
  capture: (locations: ReportFrame[]) => Promise<string>,
  recover?: (eventId: string) => T,
): Promise<T> {
  try {
    return await operation();
  } catch (error) {
    let id: string;
    try {
      id = await capture(framesOf(error));
    } catch {
      throw error;
    }
    if (recover) return recover(id);
    throw error;
  }
}
