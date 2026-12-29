import { EN } from "./en";
import { RU } from "./ru";
import type { UiLang, UiStrings } from "./types";

export function resolveUiLang(code: string | null | undefined): UiLang {
  return code === "en" ? "en" : "ru";
}

export function localizeBackendError(raw: string, langCode?: string | null): string {
  const isEn = resolveUiLang(langCode) === "en";
  const trimmed = raw.trim();
  if (trimmed === "AI_EMPTY_REASONING_LIMIT") {
    return isEn
      ? "The AI model used its entire output budget on internal reasoning. Try increasing output tokens, choosing a non-reasoning model, or re-running."
      : "Модель ИИ потратила весь лимит ответа на внутренние размышления. Попробуйте повторить разбор или выбрать не-reasoning модель.";
  }
  if (trimmed === "AI_CONTENT_FILTERED") {
    return isEn
      ? "The AI provider blocked the response via content filter."
      : "Провайдер ИИ заблокировал ответ фильтром контента.";
  }
  if (trimmed.startsWith("AI_REFUSAL:")) {
    const detail = trimmed.slice("AI_REFUSAL:".length).trim();
    return isEn ? `AI refused to respond: ${detail}` : `Модель ИИ отказала в ответе: ${detail}`;
  }
  if (trimmed === "AI response returned empty text" || trimmed.startsWith("AI response returned empty text")) {
    return isEn
      ? "The AI model returned an empty response. Try running again or switching the model in Settings."
      : "Модель ИИ вернула пустой ответ. Попробуйте запустить разбор ещё раз или выберите другую модель в Настройках.";
  }
  if (
    trimmed === "AI_NO_JSON_OBJECT" ||
    trimmed === "AI response did not contain a JSON object"
  ) {
    return isEn
      ? "The AI model returned an invalid summary format instead of JSON. Try running again or switching to another model."
      : "Модель ИИ вернула ответ в некорректном формате вместо JSON. Попробуйте повторить разбор или выбрать другую модель.";
  }
  if (trimmed === "AI analysis is disabled in Settings") {
    return isEn
      ? "AI analysis is disabled. Enable Local or Cloud AI in Settings."
      : "ИИ-разбор выключен. Включите локальный или облачный ИИ в Настройках.";
  }
  if (trimmed === "No transcript turns available to analyze") {
    return isEn
      ? "There are no transcript turns to analyze."
      : "В записи нет реплик для анализа ИИ.";
  }
  if (trimmed === "DICTATION_MIC_PERMISSION_DENIED") {
    return isEn
      ? "Microphone access denied. Enable Voxi in System Settings → Privacy & Security → Microphone (in dev builds, re-grant permission after rebuilding)."
      : "Нет доступа к микрофону. Разрешите Voxi в Системных настройках → Конфиденциальность и безопасность → Микрофон (в dev-сборке после пересборки нужно выдать доступ заново).";
  }
  if (
    trimmed.includes("native capture failure: 10") ||
    trimmed.includes("native capture failure: -10")
  ) {
    return isEn
      ? "Audio capture permission denied. Grant Microphone and Screen Recording access in System Settings → Privacy & Security."
      : "Нет разрешений на захват звука. Проверьте доступ к Микрофону и Записи экрана в Системных настройках → Конфиденциальность и безопасность.";
  }
  return trimmed;
}


export function getStrings(lang: string | null | undefined): UiStrings {
  return resolveUiLang(lang) === "en" ? EN : RU;
}
