import { useEffect, useState } from "react";

import { getCurrentWindow } from "@tauri-apps/api/window";

import {
  getLiveScreenshotContext,
  saveLiveScreenshotAnnotations,
  type LiveScreenshotContext,
} from "../api";
import { BrandMark } from "../components/BrandMark";
import { ScreenshotAnnotator } from "../components/ScreenshotAnnotator";
import { getStrings } from "../i18n";
import { readInitialUiLanguage } from "./appStorage";

export function QuickAnnotateHud({
  convId,
  shotId,
}: {
  convId: string;
  shotId: string;
}) {
  const [ctx, setCtx] = useState<LiveScreenshotContext | null>(null);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    void getLiveScreenshotContext(convId, shotId)
      .then((res) => {
        if (!cancelled) setCtx(res);
      })
      .catch((e) => {
        if (!cancelled) setErr(e instanceof Error ? e.message : String(e));
      });
    return () => {
      cancelled = true;
    };
  }, [convId, shotId]);

  const closeHud = () => {
    try {
      void getCurrentWindow().close();
    } catch {
      window.close();
    }
  };

  const showFallback = Boolean(err) || !ctx;

  useEffect(() => {
    if (!showFallback) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        closeHud();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showFallback]);

  if (err) {
    const hudStrings = getStrings(readInitialUiLanguage());
    return (
      <div className="annotator-hud quick-annotate-error" role="alert" style={{ padding: 24 }}>
        <p>{err}</p>
        <button type="button" className="btn btn--ghost" onClick={closeHud}>
          {hudStrings.transcript.annotatorClose}
        </button>
      </div>
    );
  }
  if (!ctx) {
    return (
      <div
        className="annotator-hud"
        role="status"
        aria-busy="true"
        style={{ alignItems: "center", justifyContent: "center" }}
      >
        <BrandMark mood="idle" />
      </div>
    );
  }

  return (
    <ScreenshotAnnotator
      conversationId={convId}
      screenshot={ctx.screenshot}
      audioBaseUrl={ctx.audio_base_url}
      uiLanguage={ctx.ui_language}
      quickMode
      onSave={async (annotations, caption) => {
        await saveLiveScreenshotAnnotations(convId, shotId, annotations, caption);
      }}
      onClose={closeHud}
    />
  );
}

