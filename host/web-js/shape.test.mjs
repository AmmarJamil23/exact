// A lone UTF-16 surrogate is no string on the web, as on native hosts (LLP 1146 D6).
import { expect, test } from 'bun:test';
import { conforms, failureCode, loneSurrogate, roleIndex } from './shape.js';

test('reusing more records does not read the list type more often', () => {
  function reads(n) {
    const rows = Array.from({ length: n }, (_, i) => ['old', i]);
    let count = 0;
    const type = new Proxy(Object('[{sn}'), { get(t, key) { count++; return t[key]; } });
    expect(conforms([...rows, ['new', n]], type, [0], rows)).toBe(true);
    return count;
  }
  expect(reads(100)).toBe(reads(1));
});

test('a list checks changed rows and the field after the list even when it reuses other rows', () => {
  const type = '{[{sn}b}', a = ['a', 1], b = ['b', 2], old = [[a, b], true];
  expect(conforms(old, type)).toBe(true);
  for (const rows of [[], [a], [a, b], [a, ['c', 3]], [['c', 3], b]]) {
    expect(conforms([rows, false], type, [0], old)).toBe(true);
    expect(conforms([rows, 0], type, [0], old)).toBe(false);
  }
  for (const rows of [[a, ['b', NaN]], [[1, 2], b], [a, b, undefined]]) {
    expect(conforms([rows, true], type, [0], old)).toBe(false);
  }
});

test('a changed record can reuse an inner list without hiding an invalid field', () => {
  const type = '[{[nb}', values = [1, 2], row = [values, true], old = [row, row];
  expect(conforms([[values, false], row], type, [0], old)).toBe(true);
  const cursor = [0];
  expect(conforms([row, [values, 0]], type, cursor, old)).toBe(false);
  expect(cursor[0]).toBe(type.indexOf('b') + 1);
});

test('a string with a lone surrogate does not conform, and is said', () => {
  const cut = '😀 reply'.slice(0, 1); // half an emoji, as `.slice(0, n)` through one leaves it
  expect(conforms('a 😀', 's')).toBe(true);
  expect(conforms(cut, 's')).toBe(false);
  expect(conforms(['ok', cut], '[s')).toBe(false);
  expect(conforms([cut], '{s}')).toBe(false);
  expect(loneSurrogate([['ok'], ['x', cut]])).toBe(true);
  expect(loneSurrogate(['a 😀', 3, null])).toBe(false);
});

// A fetch failure's kind is the module's text: one that names an inherited member is no kind of failure.
test('a fetch failure whose kind names an inherited member is a plain error', () => {
  expect(['Network', 'constructor', 'toString', '__proto__'].map(kind => failureCode({ name: 'FetchError', kind }))).toEqual(['offline', 'error', 'error', 'error']);
});

test('an accent fallback names a flat role and refuses nested tints without recursing', () => {
  const roles = [['AccentColor', '', true, true, 'AccentColor']];
  expect(roleIndex('var(--exact-accent, AccentColor)', roles)).toBe(0);
  expect(roleIndex('var(--exact-accent, var(--exact-accent, AccentColor))', roles)).toBe(-1);
  const nested = 'var(--exact-accent,'.repeat(50_000) + 'AccentColor' + ')'.repeat(50_000);
  expect(roleIndex(nested, roles)).toBe(-1);
});
