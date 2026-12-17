import type { ReportDeployment, ReportFrame, ReportNumber, ReportTag } from 'local/reporter';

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

// pass the metadata of the update that actually launched. a downloaded update can still be pending.
export type RunningUpdate = {
  updateId: string | null;
  channel: string | null;
  runtimeVersion: string | null;
  isEmbeddedLaunch: boolean;
  isEmergencyLaunch: boolean;
  isUsingEmbeddedAssets: boolean;
  launchDuration?: number;
  checkAutomatically?: string;
  createdAt?: string;
  groupId?: string;
  owner?: string;
  slug?: string;
};

export function withExpoUpdate(deployment: ReportDeployment, update: RunningUpdate): ReportDeployment {
  const flags = [
    { key: 'is_enabled', value: true },
    { key: 'is_embedded_launch', value: update.isEmbeddedLaunch },
    { key: 'is_emergency_launch', value: update.isEmergencyLaunch },
    { key: 'is_using_embedded_assets', value: update.isUsingEmbeddedAssets },
  ];
  const strings: ReportTag[] = [];
  const tags = deployment.tags.slice();
  const numbers: ReportNumber[] = [];
  function identify(key: string, raw: string | null) {
    if (!raw) return;
    const value = raw.toLowerCase();
    strings.push({ key, value });
    tags.push({ key: 'expo.updates.' + key, value });
  }
  identify('update_id', update.updateId);
  identify('runtime_version', update.runtimeVersion);
  identify('channel', update.channel);
  if (update.checkAutomatically) {
    strings.push({ key: 'check_automatically', value: update.checkAutomatically.toLowerCase() });
  }
  if (update.createdAt) strings.push({ key: 'created_at', value: update.createdAt });
  const duration = update.launchDuration;
  if (duration !== undefined && Number.isFinite(duration) && duration >= 0) {
    numbers.push({ key: 'launch_duration', value: duration });
  }

  if (update.updateId) tags.push({ key: 'expo-update-id', value: update.updateId });
  tags.push({ key: 'expo-is-embedded-update', value: String(update.isEmbeddedLaunch) });
  if (update.isEmergencyLaunch) tags.push({ key: 'expo.updates.emergency_launch', value: 'true' });
  const { groupId, owner, slug } = update;
  const segment = /^[a-zA-Z0-9_-]+$/;
  if (!update.isEmbeddedLaunch && groupId && segment.test(groupId)) {
    tags.push({ key: 'expo-update-group-id', value: groupId });
    if (owner && slug && segment.test(owner) && segment.test(slug)) {
      tags.push({
        key: 'expo-update-debug-url',
        value: `https://expo.dev/accounts/${owner}/projects/${slug}/updates/${groupId}`,
      });
    }
  }
  const contexts = deployment.contexts.concat([{ name: 'ota_updates', strings, flags, numbers }]);
  return { ...deployment, tags, contexts };
}
