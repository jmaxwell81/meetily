// "Strata (local)" is a preset of the custom OpenAI-compatible provider:
// no new provider id is persisted, so the choice lives in customOpenAIConfig.
export const STRATA_DEFAULT_ENDPOINT = 'http://127.0.0.1:8082/v1';

export interface StrataPreset {
  endpoint: string;
  model: string;
  models: string[];
}

function normalize(endpoint: string): string {
  return endpoint.trim().replace(/\/+$/, '').toLowerCase().replace('://localhost:', '://127.0.0.1:');
}

export function isStrataEndpoint(endpoint?: string | null): boolean {
  return !!endpoint && normalize(endpoint) === normalize(STRATA_DEFAULT_ENDPOINT);
}

/** Value shown in the provider dropdown: Strata is a view over custom-openai. */
export function providerSelectValue(provider: string, customEndpoint?: string | null): string {
  return provider === 'custom-openai' && isStrataEndpoint(customEndpoint) ? 'strata' : provider;
}
