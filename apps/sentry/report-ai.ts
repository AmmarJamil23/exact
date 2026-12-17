import type { ReportTrace } from 'local/reporter';
import { reportFields, type Tracing, withTrace } from './report';

const generations = Object.freeze([
  'chat', 'generate_content', 'text_completion', 'responses', 'embeddings', 'decide', 'extract',
] as const);
type Generation = typeof generations[number];
export type AIOperation = {
  parent?: ReportTrace | null;
  agent?: string;
  pipeline?: string;
  conversationId?: string;
} & (
  | { operation: 'invoke_agent'; agent: string }
  | { operation: 'execute_tool'; tool: string }
  | { operation: Generation; provider: string; model: string; maxTokens?: number; temperature?: number }
);

export type AIUsage = {
  responseModel?: string;
  inputTokens?: number;
  outputTokens?: number;
  cacheReadTokens?: number;
  cacheWriteTokens?: number;
  reasoningTokens?: number;
  streaming?: boolean;
  firstChunkMs?: number;
};

type Attributes = Record<string, string | number | boolean>;

function label(value?: string): value is string {
  return typeof value === 'string' && /^[a-zA-Z0-9_][a-zA-Z0-9_.-]{0,95}$/.test(value);
}

function model(value?: string): value is string {
  return typeof value === 'string' && value.length <= 128 && value.split('/').every(label);
}

function count(n?: number): n is number {
  return n !== undefined && Number.isSafeInteger(n) && n >= 0;
}

// input and output totals already include cache and reasoning tokens.
function usageAttributes(usage: AIUsage): Attributes {
  const fields: Attributes = {};
  const { responseModel, inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens, reasoningTokens } = usage;
  if (model(responseModel)) fields['gen_ai.response.model'] = responseModel;
  if (count(inputTokens)) {
    fields['gen_ai.usage.input_tokens'] = inputTokens;
    const read = count(cacheReadTokens) ? cacheReadTokens : 0;
    const written = count(cacheWriteTokens) ? cacheWriteTokens : 0;
    if (read + written <= inputTokens) {
      if (count(cacheReadTokens)) fields['gen_ai.usage.cache_read.input_tokens'] = read;
      if (count(cacheWriteTokens)) fields['gen_ai.usage.cache_creation.input_tokens'] = written;
    }
  }
  if (count(outputTokens)) {
    fields['gen_ai.usage.output_tokens'] = outputTokens;
    if (count(reasoningTokens) && reasoningTokens <= outputTokens) {
      fields['gen_ai.usage.reasoning.output_tokens'] = reasoningTokens;
    }
    if (count(inputTokens) && count(inputTokens + outputTokens)) {
      fields['gen_ai.usage.total_tokens'] = inputTokens + outputTokens;
    }
  }
  const { streaming, firstChunkMs } = usage;
  if (typeof streaming === 'boolean') fields['gen_ai.response.streaming'] = streaming;
  if (streaming === true && firstChunkMs !== undefined && Number.isFinite(firstChunkMs) && firstChunkMs >= 0) {
    fields['gen_ai.response.time_to_first_chunk'] = firstChunkMs / 1000;
  }
  return fields;
}

function describe(request: AIOperation) {
  const { operation, agent, pipeline, conversationId, parent } = request;
  const fields: Attributes = { 'gen_ai.operation.name': operation };
  if (label(agent)) fields['gen_ai.agent.name'] = agent;
  if (label(pipeline)) fields['gen_ai.pipeline.name'] = pipeline;
  if (typeof conversationId === 'string' && /^(?:[a-f0-9]{32}|[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12})$/i.test(conversationId)) {
    fields['gen_ai.conversation.id'] = conversationId;
  }
  if (operation === 'invoke_agent') return label(agent) ? { name: agent, fields, operation, parent } : null;
  if (operation === 'execute_tool') {
    const { tool } = request;
    if (!label(tool)) return null;
    fields['gen_ai.tool.name'] = tool;
    return { name: tool, fields, operation, parent };
  }
  const { provider, model: requested, maxTokens, temperature } = request;
  if (!generations.includes(operation) || !label(provider) || !model(requested)) return null;
  fields['gen_ai.provider.name'] = provider;
  fields['gen_ai.request.model'] = requested;
  if (count(maxTokens)) fields['gen_ai.request.max_tokens'] = maxTokens;
  if (temperature !== undefined && Number.isFinite(temperature)) fields['gen_ai.request.temperature'] = temperature;
  return { name: requested, fields, operation, parent };
}

export async function traceAI<T>(
  recorder: Tracing,
  request: AIOperation,
  run: (trace: ReportTrace | null) => T | Promise<T>,
  usage?: (result: T) => AIUsage | null,
): Promise<T> {
  let work;
  try { work = describe(request); } catch {}
  if (!work) return run(null);
  const { operation, parent } = work;
  const span = { name: operation + ' ' + work.name, operation: 'gen_ai.' + operation, parent };
  return withTrace(recorder, span, async (trace, outcome) => {
    outcome.attributes = reportFields(work.fields);
    const result = await run(trace);
    if (trace?.sampled && usage && operation !== 'invoke_agent' && operation !== 'execute_tool') {
      try {
        const counts = usage(result);
        if (counts) outcome.attributes = reportFields({ ...work.fields, ...usageAttributes(counts) });
      } catch {}
    }
    return result;
  });
}
