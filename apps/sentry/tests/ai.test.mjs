import { expect, test } from 'bun:test';
import { traceAI } from '../report-ai.ts';
import { suppressTracing } from '../report.ts';
import { readyReceiver } from './receiver.mjs';

const conversationId = '9cab410b-38ad-4f6f-9689-ed2090752d19';
const agent = { agent: 'ShopAssistant', pipeline: 'checkout', conversationId };
const chat = { operation: 'chat', provider: 'example', model: 'shop/mini-2' };
const spans = items => items.filter(([header]) => header.type === 'span').flatMap(([, data]) => data.items);
const fields = span => Object.fromEntries(Object.entries(span.attributes).map(([key, data]) => [key, data.value]));

test('AI calls link to the agent without recording content, arguments, tokens twice or error text', async () => {
  const { reporter, items } = await readyReceiver();
  const answer = { text: 'secret response' };
  const failure = new Error('secret failure');
  const result = await traceAI(reporter, { ...agent, operation: 'invoke_agent' }, async parent => {
    const request = { ...chat, ...agent, parent, prompt: 'secret input', temperature: 0.25, maxTokens: 170 };
    const output = await traceAI(reporter, request, () => answer, () => ({
      responseModel: 'shop/mini-2.7', inputTokens: 102, outputTokens: 78,
      cacheReadTokens: 41, cacheWriteTokens: 9, reasoningTokens: 44, streaming: true, firstChunkMs: 124,
      message: 'secret output',
    }));
    const tool = { ...agent, parent, operation: 'execute_tool', tool: 'findOrder', args: ['secret'] };
    await expect(traceAI(reporter, tool, async () => { throw failure; })).rejects.toBe(failure);
    return output;
  });
  expect(result).toBe(answer);
  await reporter.destroy();
  const [model, tool, root] = spans(items);
  expect(root.name).toBe('invoke_agent ShopAssistant');
  expect(model.name).toBe('chat shop/mini-2');
  expect(tool.name).toBe('execute_tool findOrder');
  for (const child of [model, tool]) {
    expect(child.parent_span_id).toBe(root.span_id);
    expect(child.trace_id).toBe(root.trace_id);
  }
  for (const span of [root, model, tool]) {
    const data = fields(span);
    expect(data['sentry.op']).toBe('gen_ai.' + data['gen_ai.operation.name']);
    expect(data['gen_ai.agent.name']).toBe(agent.agent);
    expect(data['gen_ai.pipeline.name']).toBe(agent.pipeline);
    expect(data['gen_ai.conversation.id']).toBe(conversationId);
  }
  expect(fields(tool)).toMatchObject({ 'gen_ai.tool.name': 'findOrder', 'sentry.status.message': 'internal_error' });
  expect(fields(model)).toMatchObject({
    'gen_ai.provider.name': 'example', 'gen_ai.request.model': chat.model, 'gen_ai.response.model': 'shop/mini-2.7',
    'gen_ai.request.max_tokens': 170, 'gen_ai.request.temperature': 0.25, 'gen_ai.response.streaming': true,
    'gen_ai.response.time_to_first_chunk': 0.124, 'gen_ai.usage.input_tokens': 102, 'gen_ai.usage.output_tokens': 78,
    'gen_ai.usage.total_tokens': 180, 'gen_ai.usage.reasoning.output_tokens': 44, 'gen_ai.usage.cache_read.input_tokens': 41,
    'gen_ai.usage.cache_creation.input_tokens': 9,
  });
  expect(JSON.stringify(items)).not.toContain('secret');
});

test('bad names and unreadable metadata cannot break the operation or turn into span text', async () => {
  const { reporter, items } = await readyReceiver();
  const calls = [];
  const run = trace => { calls.push(trace); return 1; };
  const invalid = [
    { ...chat, operation: 'secret' }, { ...chat, model: 'secret?token' },
    { ...chat, provider: 'https://secret' }, { operation: 'invoke_agent', agent: 'secret text' },
    { operation: 'execute_tool', tool: 'run(secret)' }, { get operation() { throw new Error('secret'); } },
  ];
  for (const request of invalid) expect(await traceAI(reporter, request, run)).toBe(1);
  expect(calls).toEqual(Array(invalid.length).fill(null));
  for (const operation of ['chat', 'generate_content', 'text_completion', 'responses', 'embeddings', 'decide', 'extract']) {
    const request = { ...chat, operation, conversationId: 'secret', maxTokens: -1, temperature: Infinity };
    expect(await traceAI(reporter, request, run, () => { throw new Error('secret'); })).toBe(1);
  }
  await reporter.destroy();
  expect(spans(items)).toHaveLength(7);
  expect(JSON.stringify(items)).not.toMatch(/secret|conversation.id|request.max_tokens|request.temperature/);
});

test('unsampled requests skip the usage reader and inconsistent counts stay out of the report', async () => {
  const { reporter, items } = await readyReceiver();
  const usage = { inputTokens: 7, outputTokens: 2, cacheReadTokens: 6, cacheWriteTokens: 2, reasoningTokens: 3 };
  let reads = 0;
  const run = r => traceAI(r, chat, () => true, () => { reads++; return usage; });
  await run({ ...reporter, tracesSampler: () => false });
  await suppressTracing(reporter, run);
  await run(reporter);
  expect(reads).toBe(1);
  await traceAI(reporter, chat, () => true, () => ({ inputTokens: -1, outputTokens: 3.5, firstChunkMs: Infinity }));
  await reporter.destroy();
  const [counts, missing] = spans(items).map(fields);
  expect(counts['gen_ai.usage.total_tokens']).toBe(9);
  expect(JSON.stringify(counts)).not.toMatch(/usage.cache|usage.reasoning/);
  expect(JSON.stringify(missing)).not.toMatch(/gen_ai.usage|time_to_first_chunk/);
});
