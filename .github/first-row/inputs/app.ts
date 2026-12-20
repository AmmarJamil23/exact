import type { Answer, Result } from './app.contract.d.ts';

const origin = 'http://127.0.0.1:18736';
export const grants = `net.fetch ${origin}`;

type Train = Result<'timetable'>[number];

function isTrain(value: unknown, index: number): value is Train {
  return value !== null && typeof value === 'object'
    && 'number' in value && value.number === index + 1
    && 'code' in value && typeof value.code === 'string'
    && 'line' in value && typeof value.line === 'number'
    && Number.isInteger(value.line) && value.line >= 0 && value.line < 7;
}

export const answer: Answer = async (_source, [count]) => {
  if (count === 0) return [];
  const response = await fetch(`${origin}/departures/${count}`);
  if (!response.ok) throw new Error('Could not fetch departure times');
  const data: unknown = await response.json();
  if (!Array.isArray(data) || data.length !== count || !data.every(isTrain)) {
    throw new Error('Check the trains in the platform timetable');
  }
  return data;
};
