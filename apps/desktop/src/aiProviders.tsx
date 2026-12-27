import type { ReactNode } from "react";

import {
  IconApple,
  IconClaude,
  IconDeepSeek,
  IconGemini,
  IconGroq,
  IconLlamaCpp,
  IconLmStudio,
  IconMistral,
  IconOllama,
  IconOpenAi,
  IconOpenRouter,
  IconSparkles,
  IconVllm,
  IconXai,
} from "./components/icons";
import type { AiProvider, AiProviderProfile, AiSettings } from "./model";

export interface AiPreset {
  label: string;
  base_url: string;
  model: string;
  icon?: ReactNode;
  recommendedModels: readonly string[];
}

export const AI_PRESETS: Record<Exclude<AiProvider, "disabled">, readonly AiPreset[]> = {
  apple_intelligence: [],
  local: [
    {
      label: "Ollama",
      base_url: "http://127.0.0.1:11434/v1",
      model: "qwen3:8b",
      icon: <IconOllama />,
      recommendedModels: [
        "qwen3:8b",
        "qwen3:14b",
        "gemma3:12b",
        "vikhr-yandexgpt-5-lite-8b-it",
        "t-lite-it-1.0",
        "qwen2.5:7b",
      ],
    },
    {
      label: "LM Studio",
      base_url: "http://127.0.0.1:1234/v1",
      model: "qwen3-8b",
      icon: <IconLmStudio />,
      recommendedModels: [
        "qwen3-8b",
        "qwen3-14b",
        "gemma-3-12b-it",
        "vikhr-yandexgpt-5-lite-8b-it",
      ],
    },
    {
      label: "llama-server",
      base_url: "http://127.0.0.1:8080/v1",
      model: "Qwen3-8B-Q6_K",
      icon: <IconLlamaCpp />,
      recommendedModels: [
        "Qwen3-8B-Q6_K",
        "Qwen3-14B-Q4_K_M",
        "Vikhr-YandexGPT-5-Lite-8B-it-Q6_K",
        "T-lite-it-1.0-Q6_K",
      ],
    },
    {
      label: "vLLM",
      base_url: "http://127.0.0.1:8000/v1",
      model: "Qwen/Qwen3-8B",
      icon: <IconVllm />,
      recommendedModels: [
        "Qwen/Qwen3-8B",
        "Qwen/Qwen3-14B",
        "google/gemma-3-12b-it",
      ],
    },
  ],
  cloud: [
    {
      label: "OpenRouter",
      base_url: "https://openrouter.ai/api/v1",
      model: "google/gemini-2.5-flash",
      icon: <IconOpenRouter />,
      recommendedModels: [
        "google/gemini-2.5-flash",
        "anthropic/claude-sonnet-4",
        "openai/gpt-4.1-mini",
        "deepseek/deepseek-chat-v3-0324",
        "qwen/qwen3-32b",
      ],
    },
    {
      label: "OpenAI",
      base_url: "https://api.openai.com/v1",
      model: "gpt-4.1-mini",
      icon: <IconOpenAi />,
      recommendedModels: ["gpt-4.1-mini", "gpt-4.1", "gpt-4o-mini", "o4-mini"],
    },
    {
      label: "Claude",
      base_url: "https://api.anthropic.com/v1",
      model: "claude-sonnet-4-20250514",
      icon: <IconClaude />,
      recommendedModels: [
        "claude-sonnet-4-20250514",
        "claude-3-7-sonnet-latest",
        "claude-3-5-haiku-latest",
      ],
    },
    {
      label: "Gemini",
      base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
      model: "gemini-2.5-flash",
      icon: <IconGemini />,
      recommendedModels: [
        "gemini-2.5-flash",
        "gemini-2.5-pro",
        "gemini-2.0-flash",
      ],
    },
    {
      label: "DeepSeek",
      base_url: "https://api.deepseek.com/v1",
      model: "deepseek-chat",
      icon: <IconDeepSeek />,
      recommendedModels: ["deepseek-chat", "deepseek-reasoner"],
    },
    {
      label: "xAI",
      base_url: "https://api.x.ai/v1",
      model: "grok-3-mini",
      icon: <IconXai />,
      recommendedModels: ["grok-3-mini", "grok-3", "grok-2-latest"],
    },
    {
      label: "Groq",
      base_url: "https://api.groq.com/openai/v1",
      model: "llama-3.3-70b-versatile",
      icon: <IconGroq />,
      recommendedModels: [
        "llama-3.3-70b-versatile",
        "qwen/qwen3-32b",
        "meta-llama/llama-4-scout-17b-16e-instruct",
      ],
    },
    {
      label: "Mistral",
      base_url: "https://api.mistral.ai/v1",
      model: "mistral-small-latest",
      icon: <IconMistral />,
      recommendedModels: [
        "mistral-small-latest",
        "mistral-medium-latest",
        "mistral-large-latest",
      ],
    },
  ],
};

export function findAiPreset(
  provider: AiProvider,
  baseUrl: string,
): AiPreset | undefined {
  if (provider === "disabled") return undefined;
  const normalized = baseUrl.trim().replace(/\/+$/, "").toLowerCase();
  return AI_PRESETS[provider].find(
    (preset) => preset.base_url.replace(/\/+$/, "").toLowerCase() === normalized,
  );
}

export function aiProfileKey(provider: AiProvider, baseUrl: string): string {
  if (provider === "disabled") return "disabled";
  if (provider === "apple_intelligence") return "apple_intelligence";
  const matched = findAiPreset(provider, baseUrl);
  if (matched) {
    return `${provider}:${matched.label.toLowerCase().replace(/[^a-z0-9]+/g, "_")}`;
  }
  return `${provider}:custom`;
}

export function recordRecentModel(
  recent: readonly string[] | undefined,
  model: string,
): string[] {
  const trimmed = model.trim();
  const prev = (recent ?? []).filter((m) => m.trim() !== "");
  if (!trimmed) return prev.slice(0, 8);
  return [trimmed, ...prev.filter((m) => m !== trimmed)].slice(0, 8);
}

export function withSnapshottedProfile(
  ai: AiSettings,
  extraModels?: readonly string[],
  verified?: boolean,
): Record<string, AiProviderProfile> {
  const profiles: Record<string, AiProviderProfile> = {
    ...(ai.profiles ?? {}),
  };
  if (ai.provider === "disabled" || ai.provider === "apple_intelligence") {
    return profiles;
  }
  const key = aiProfileKey(ai.provider, ai.base_url);
  const prev = profiles[key];
  const nextModels =
    extraModels && extraModels.length > 0
      ? Array.from(new Set(extraModels.map((m) => m.trim()).filter(Boolean)))
      : (prev?.cached_models ?? []);
  const isVerified =
    verified !== undefined
      ? verified
      : Boolean(prev?.verified || nextModels.length > 0);

  // Never pollute saved profiles with unverified local presets that user merely clicked on,
  // or cloud presets without an API key.
  if (ai.provider === "local" && !isVerified) {
    if (verified === false) {
      delete profiles[key];
    }
    return profiles;
  }
  if (ai.provider === "cloud" && ai.api_key.trim() === "" && !isVerified) {
    return profiles;
  }

  profiles[key] = {
    base_url: ai.base_url,
    model: ai.model,
    api_key: ai.api_key,
    cached_models: nextModels,
    verified: isVerified,
  };
  return profiles;
}

/** Resolves a recognizable brand icon even when using a custom proxy URL. */
export function resolveAiProviderIcon(
  provider: AiProvider,
  baseUrl: string,
  model?: string,
): ReactNode {
  if (provider === "apple_intelligence") return <IconApple />;
  const preset = findAiPreset(provider, baseUrl);
  if (preset?.icon) return preset.icon;

  const hay = `${baseUrl} ${model ?? ""}`.toLowerCase();
  if (hay.includes("deepseek")) return <IconDeepSeek />;
  if (hay.includes("gemini") || hay.includes("generativelanguage")) {
    return <IconGemini />;
  }
  if (hay.includes("anthropic") || hay.includes("claude")) return <IconClaude />;
  if (hay.includes("openrouter")) return <IconOpenRouter />;
  if (hay.includes("openai") || /\bgpt[-_]|^o[134]-/.test(hay)) {
    return <IconOpenAi />;
  }
  if (hay.includes("x.ai") || hay.includes("grok")) return <IconXai />;
  if (hay.includes("groq")) return <IconGroq />;
  if (hay.includes("mistral")) return <IconMistral />;
  if (hay.includes("11434") || hay.includes("ollama")) return <IconOllama />;
  if (hay.includes("1234")) return <IconLmStudio />;
  if (hay.includes("8080")) return <IconLlamaCpp />;
  if (hay.includes("8000")) return <IconVllm />;
  return <IconSparkles />;
}

export function resolveAiProviderLabel(
  provider: AiProvider,
  baseUrl: string,
  model?: string,
): string {
  if (provider === "apple_intelligence") return "Apple Intelligence";
  const preset = findAiPreset(provider, baseUrl);
  if (preset) return preset.label;
  const hay = `${baseUrl} ${model ?? ""}`.toLowerCase();
  if (hay.includes("deepseek")) return "DeepSeek";
  if (hay.includes("gemini")) return "Gemini";
  if (hay.includes("claude") || hay.includes("anthropic")) return "Claude";
  if (hay.includes("openai") || /\bgpt[-_]/.test(hay)) return "OpenAI";
  try {
    const parsed = new URL(baseUrl);
    return parsed.hostname;
  } catch {
    return provider === "local" ? "Local" : "Custom API";
  }
}

export interface AvailableAiProviderEntry {
  key: string;
  provider: Exclude<AiProvider, "disabled">;
  label: string;
  icon: ReactNode;
  base_url: string;
  api_key: string;
  activeModel: string;
  models: string[];
  isActive: boolean;
}

/** Collects all configured AI providers (current + saved profiles with keys + Apple Intelligence). */
export function listAvailableAiProviders(
  ai: AiSettings,
  appleIntelligenceAvailable = false,
): AvailableAiProviderEntry[] {
  const entries = new Map<string, AvailableAiProviderEntry>();
  const activeKey = aiProfileKey(ai.provider, ai.base_url);

  const upsert = (
    key: string,
    provider: Exclude<AiProvider, "disabled">,
    baseUrl: string,
    apiKey: string,
    model: string,
    cachedModels: readonly string[] = [],
  ) => {
    const preset = findAiPreset(provider, baseUrl);
    const models = Array.from(
      new Set(
        [
          model,
          ...cachedModels,
          ...(preset?.recommendedModels ?? []),
        ]
          .map((m) => m.trim())
          .filter(Boolean),
      ),
    );
    entries.set(key, {
      key,
      provider,
      label: resolveAiProviderLabel(provider, baseUrl, model),
      icon: resolveAiProviderIcon(provider, baseUrl, model),
      base_url: baseUrl,
      api_key: apiKey,
      activeModel: model || models[0] || "",
      models,
      isActive: key === activeKey,
    });
  };

  if (ai.provider !== "disabled") {
    if (ai.provider === "apple_intelligence") {
      entries.set("apple_intelligence", {
        key: "apple_intelligence",
        provider: "apple_intelligence",
        label: "Apple Intelligence",
        icon: <IconApple />,
        base_url: "",
        api_key: "",
        activeModel: "Apple Intelligence",
        models: ["Apple Intelligence"],
        isActive: true,
      });
    } else {
      const saved = ai.profiles?.[activeKey];
      upsert(
        activeKey,
        ai.provider,
        ai.base_url,
        ai.api_key,
        ai.model,
        saved?.cached_models ?? [],
      );
    }
  }

  for (const [key, prof] of Object.entries(ai.profiles ?? {})) {
    if (entries.has(key)) continue;
    const colon = key.indexOf(":");
    const rawProvider = colon > 0 ? key.slice(0, colon) : "";
    if (rawProvider !== "cloud" && rawProvider !== "local") continue;
    const provider = rawProvider as "cloud" | "local";
    if (!prof.base_url?.trim()) continue;
    // Cloud profiles require a saved API key; local profiles must be verified or have fetched models.
    if (provider === "cloud" && !prof.api_key?.trim()) continue;
    if (
      provider === "local" &&
      !prof.verified &&
      (!prof.cached_models || prof.cached_models.length === 0)
    ) {
      continue;
    }
    upsert(
      key,
      provider,
      prof.base_url,
      prof.api_key ?? "",
      prof.model ?? "",
      prof.cached_models ?? [],
    );
  }

  if (appleIntelligenceAvailable && !entries.has("apple_intelligence")) {
    entries.set("apple_intelligence", {
      key: "apple_intelligence",
      provider: "apple_intelligence",
      label: "Apple Intelligence",
      icon: <IconApple />,
      base_url: "",
      api_key: "",
      activeModel: "Apple Intelligence",
      models: ["Apple Intelligence"],
      isActive: false,
    });
  }

  return Array.from(entries.values());
}

/** Switches active AI provider + model while preserving the previous provider's profile & API key. */
export function applyAiProviderAndModel(
  current: AiSettings,
  target: AvailableAiProviderEntry,
  model: string,
): AiSettings {
  const profiles = withSnapshottedProfile(current);
  if (target.provider === "apple_intelligence") {
    return {
      ...current,
      provider: "apple_intelligence",
      model: "apple-intelligence",
      profiles,
    };
  }

  const nextModel = model.trim() || target.activeModel || target.models[0] || "";
  const existing = profiles[target.key];
  profiles[target.key] = {
    base_url: target.base_url,
    model: nextModel,
    api_key: target.api_key,
    cached_models: existing?.cached_models ?? [],
    ...(existing?.verified !== undefined ? { verified: existing.verified } : {}),
  };

  return {
    ...current,
    provider: target.provider,
    base_url: target.base_url,
    api_key: target.api_key,
    model: nextModel,
    profiles,
    recent_models: recordRecentModel(current.recent_models, nextModel),
  };
}
