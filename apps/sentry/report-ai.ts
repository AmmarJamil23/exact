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
  totalTokens?: number;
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
  }
  const known = (count(inputTokens) ? inputTokens : 0) + (count(outputTokens) ? outputTokens : 0);
  if (count(usage.totalTokens) && usage.totalTokens >= known) {
    fields['gen_ai.usage.total_tokens'] = usage.totalTokens;
  } else if (count(inputTokens) && count(outputTokens) && count(known)) {
    fields['gen_ai.usage.total_tokens'] = known;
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

type InputDetails = { cached_tokens?: number; cache_write_tokens?: number };
type OutputDetails = { reasoning_tokens?: number };
type TokenCounts = { input_tokens?: number; output_tokens?: number; total_tokens?: number };

// read only accounting fields from final responses. never enumerate a provider's response.
export function openAIUsage(response: {
  model?: string;
  usage?: TokenCounts & {
    input_tokens_details?: InputDetails | null;
    output_tokens_details?: OutputDetails | null;
    prompt_tokens?: number;
    completion_tokens?: number;
    prompt_tokens_details?: InputDetails | null;
    completion_tokens_details?: OutputDetails | null;
  } | null;
}): AIUsage {
  const { model, usage } = response;
  const input = usage?.input_tokens_details ?? usage?.prompt_tokens_details;
  const output = usage?.output_tokens_details ?? usage?.completion_tokens_details;
  return {
    responseModel: model, inputTokens: usage?.input_tokens ?? usage?.prompt_tokens,
    outputTokens: usage?.output_tokens ?? usage?.completion_tokens, totalTokens: usage?.total_tokens,
    cacheReadTokens: input?.cached_tokens, cacheWriteTokens: input?.cache_write_tokens,
    reasoningTokens: output?.reasoning_tokens,
  };
}

export function anthropicUsage(response: {
  model?: string;
  usage?: TokenCounts & { cache_read_input_tokens?: number | null; cache_creation_input_tokens?: number | null };
}): AIUsage {
  const { model, usage } = response;
  const read = usage?.cache_read_input_tokens ?? undefined;
  const written = usage?.cache_creation_input_tokens ?? undefined;
  const input = usage?.input_tokens;
  return {
    responseModel: model,
    inputTokens: count(input) && count(read ?? 0) && count(written ?? 0) ? input + (read ?? 0) + (written ?? 0) : undefined,
    cacheReadTokens: read, cacheWriteTokens: written, outputTokens: usage?.output_tokens,
  };
}

export function googleGenAIUsage(response: {
  modelVersion?: string;
  usageMetadata?: {
    promptTokenCount?: number; candidatesTokenCount?: number; totalTokenCount?: number;
    thoughtsTokenCount?: number; cachedContentTokenCount?: number;
  };
}): AIUsage {
  const { modelVersion, usageMetadata: usage } = response;
  const text = usage?.candidatesTokenCount;
  const thoughts = usage?.thoughtsTokenCount;
  const hasOutput = text !== undefined || thoughts !== undefined;
  return {
    responseModel: modelVersion, inputTokens: usage?.promptTokenCount, totalTokens: usage?.totalTokenCount,
    outputTokens: hasOutput && count(text ?? 0) && count(thoughts ?? 0) ? (text ?? 0) + (thoughts ?? 0) : undefined,
    reasoningTokens: thoughts, cacheReadTokens: usage?.cachedContentTokenCount,
  };
}

export function langChainUsage(message: {
  usage_metadata?: TokenCounts & {
    input_token_details?: { cache_read?: number; cache_creation?: number };
    output_token_details?: { reasoning?: number };
  };
  response_metadata?: { model_name?: string; model?: string };
}): AIUsage {
  const { usage_metadata: usage, response_metadata: metadata } = message;
  return {
    responseModel: metadata?.model_name ?? metadata?.model,
    inputTokens: usage?.input_tokens, outputTokens: usage?.output_tokens, totalTokens: usage?.total_tokens,
    cacheReadTokens: usage?.input_token_details?.cache_read, cacheWriteTokens: usage?.input_token_details?.cache_creation,
    reasoningTokens: usage?.output_token_details?.reasoning,
  };
}
