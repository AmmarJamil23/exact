import { test, expect } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { androidFaces, appFunctionsSource, functionIdConstant, writeAppFunctions } from './appfunctions.mjs';

const logPages = {
  signature: { name: 'logPages', description: 'Set the page you\'re on in a book.', consequence: 'writes',
    parameters: [['id', 'string'], ['page', 'number']], returns: null },
  face: { title: 'Log Pages', doors: ['apple', 'android', 'web'], digest: 'd1',
    parameters: { id: { title: 'Book', entity: 'book' }, page: { title: 'Page', description: 'The page you have read up to.', type: 'integer' } } },
};
const titled = {
  signature: { name: 'in', description: 'Costs $5 "now".', consequence: 'reads',
    parameters: [['kind', 'enum<"a","b">'], ['ratio', 'number'], ['on', 'bool'], ['note', 'option<string>']], returns: 'string' },
  face: { doors: ['android'], digest: 'd2' },
};

test('only faces whose doors name android are compiled', () => {
  const compat = { inputs: { faces: [logPages, { ...titled, face: { ...titled.face, doors: ['apple'] } }] } };
  expect(androidFaces(compat).map(f => f.signature.name)).toEqual(['logPages']);
  expect(androidFaces({})).toEqual([]);
});

test('a face becomes a declared function that calls the door with its digest, its arguments and its entities', () => {
  const source = appFunctionsSource([logPages], { book: { title: 'Book' } });
  expect(source).toContain('@AppFunctionServiceEntryPoint(serviceName = "ExactAppFunctionService", appFunctionXmlFileName = "exact_app_functions")');
  expect(source).toContain('@AppFunctionInstruction("Log Pages: Set the page you\'re on in a book.")\n    suspend fun logPages(');
  expect(source.match(/@AppFunctionDeclaration\(/g)).toHaveLength(1);
  expect(source).toContain('@AppFunctionInstruction("Book: title or id") id: String,');
  expect(source).toContain('@AppFunctionInstruction("Page: The page you have read up to.") page: Long,');
  expect(source).toContain('call("logPages", "d1", JSONObject().put("id", id).put("page", page), mapOf("id" to "book"))');
  expect(source).toContain('"logPages" to ExactAppFunctionService.FUNCTION_ID_LOG_PAGES,');
});

test('each plan type has its Kotlin type, a value is read back as its type, and names and text are escaped', () => {
  const source = appFunctionsSource([titled]);
  expect(source).toContain('suspend fun `in`(');
  expect(source).toContain('@AppFunctionStringValueConstraint(enumValues = ["a", "b"]) kind: String,');
  expect(source).toContain('ratio: Double,');
  expect(source).toContain('on: Boolean,');
  expect(source).toContain('note: String? = null,');
  expect(source).toContain('.put("note", note ?: JSONObject.NULL)');
  expect(source).toContain('@AppFunctionInstruction("Costs \\$5 \\"now\\".")');
  expect(source).toContain('): String = call("in", "d2", ');
  expect(source).toContain(' as String\n');
});

test('a value of no AppFunctions type and a name Kotlin cannot have are refused', () => {
  const typed = (type) => ({ ...titled, signature: { ...titled.signature, parameters: [['x', type]] } });
  expect(() => appFunctionsSource([typed('Book{id:string}')])).toThrow(/no AppFunctions type/);
  expect(() => appFunctionsSource([{ ...titled, signature: { ...titled.signature, name: 'a-b' } }])).toThrow(/not a name/);
});

test('the id constant follows the compiler\'s naming', () => {
  expect(functionIdConstant('logPages')).toBe('FUNCTION_ID_LOG_PAGES');
  expect(functionIdConstant('addToShelf')).toBe('FUNCTION_ID_ADD_TO_SHELF');
  expect(functionIdConstant('readURL')).toBe('FUNCTION_ID_READ_U_R_L');
  expect(functionIdConstant('add2Book')).toBe('FUNCTION_ID_ADD2BOOK');
  expect(functionIdConstant('ABC')).toBe('FUNCTION_ID_ABC');
});

test('the source is written only for an app with an android face, and replaces the last', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-appfunctions-'));
  try {
    const out = resolve(dir, 'appfunctions'), file = resolve(out, 'java/exact/app/ExactAppFunctions.kt');
    expect(writeAppFunctions(out, { inputs: { faces: [logPages] } }, {})).toBe(true);
    expect(readFileSync(file, 'utf8')).toContain('fun logPages(');
    expect(writeAppFunctions(out, { inputs: {} }, {})).toBe(false);
    expect(existsSync(file)).toBe(false);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
