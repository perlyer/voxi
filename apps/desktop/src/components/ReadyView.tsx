import { useEffect, useRef, useState } from "react";

import {
  generateMeetingBrief,
  getUpcomingMeetings,
  startRecordingForMeeting,
} from "../api";
import { getStrings } from "../i18n";
import {
  engineBadgeLabel,
  isActiveEngineReady,
  type CalendarMeeting,
  type DesktopViewState,
} from "../model";
import { BrandMark } from "./BrandMark";
import { MarkdownView } from "./MarkdownView";
import {
  IconChevronRight,
  IconCpu,
  IconMic,
  IconOpenAi,
  IconRecordDot,
  IconRefresh,
  IconSber,
  IconSettings,
  IconSparkles,
  IconUpload,
} from "./icons";

export interface ReadyViewProps {
  view: DesktopViewState;
  pending: boolean;
  defaultMicrophone?: string | null;
  onStart: () => void;
  onImportAudio?: () => void;
  onOpenSettings: () => void;
  onOpenOnboarding?: () => void;
  onNotify?: (message: string, isError?: boolean) => void;
}

export function ReadyView({
  view,
  pending,
  defaultMicrophone = null,
  onStart,
  onImportAudio,
  onOpenSettings,
  onOpenOnboarding,
  onNotify,
}: ReadyViewProps) {
  const readyForAsr = isActiveEngineReady(view);
  const s = getStrings(view.settings.ui_language).ready;
  const calendarEnabled = view.settings.calendar?.enabled ?? false;
  const [meetings, setMeetings] = useState<CalendarMeeting[]>([]);
  const [expandedBriefUid, setExpandedBriefUid] = useState<string | null>(null);
  const [generatingUids, setGeneratingUids] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [refreshingMeetings, setRefreshingMeetings] = useState(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadMeetings = (showErrorToast = false) => {
    setRefreshingMeetings(true);
    return Promise.resolve(getUpcomingMeetings(false))
      .then((list) => {
        if (mountedRef.current && Array.isArray(list)) {
          setMeetings(list.slice(0, 4));
        }
      })
      .catch((err) => {
        if (mountedRef.current && showErrorToast) {
          onNotify?.(err instanceof Error ? err.message : String(err), true);
        }
      })
      .finally(() => {
        if (mountedRef.current) setRefreshingMeetings(false);
      });
  };

  useEffect(() => {
    if (!calendarEnabled) {
      setMeetings([]);
      return;
    }
    let active = true;
    void Promise.resolve(getUpcomingMeetings(false))
      .then((list) => {
        if (active && Array.isArray(list)) setMeetings(list.slice(0, 4));
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [calendarEnabled]);

  const handleToggleBrief = (meeting: CalendarMeeting) => {
    if (expandedBriefUid === meeting.uid) {
      setExpandedBriefUid(null);
      return;
    }
    if (meeting.brief_markdown) {
      setExpandedBriefUid(meeting.uid);
      return;
    }
    setGeneratingUids((prev) => {
      const next = new Set(prev);
      next.add(meeting.uid);
      return next;
    });
    void Promise.resolve(generateMeetingBrief(meeting))
      .then((res) => {
        if (!mountedRef.current) return;
        setMeetings((prev) =>
          prev.map((m) =>
            m.uid === meeting.uid ? { ...m, brief_markdown: res.brief_markdown } : m,
          ),
        );
        setExpandedBriefUid(meeting.uid);
      })
      .catch((err) => {
        if (mountedRef.current) {
          onNotify?.(err instanceof Error ? err.message : String(err), true);
        }
      })
      .finally(() => {
        if (!mountedRef.current) return;
        setGeneratingUids((prev) => {
          const next = new Set(prev);
          next.delete(meeting.uid);
          return next;
        });
      });
  };

  const formatCountdown = (startMs: number): string => {
    const startTime = new Date(startMs).toLocaleTimeString(
      view.settings.ui_language === "en" ? "en-US" : "ru-RU",
      { hour: "2-digit", minute: "2-digit", hour12: false },
    );
    const diffMin = Math.round((startMs - Date.now()) / 60_000);
    const rel = diffMin <= 0 ? s.upcomingNow : s.upcomingInMinutes(diffMin);
    return `${startTime} · ${rel}`;
  };

  return (
    <section className="screen screen--center screen--ready" aria-label={s.screenLabel}>
      <div className="brand-lockup brand-lockup--hero">
        <BrandMark
          className="brand-mark brand-mark--hero"
          variant="wide"
          mood="idle"
        />
        <h1 className="brand brand--hero">Voxi</h1>
      </div>

      <button
        type="button"
        className={`engine-pill ${readyForAsr ? "is-ready" : "is-setup"}`}
        onClick={onOpenSettings}
        title={getStrings(view.settings.ui_language).sidebar.settingsTooltip}
      >
        <span className="engine-pill__icon" aria-hidden="true">
          {(view.settings.asr_engine ?? "universal") === "universal" ? (
            <IconCpu />
          ) : view.settings.asr_engine === "giga_am" ? (
            <IconSber />
          ) : (
            <IconOpenAi />
          )}
        </span>
        <span>{engineBadgeLabel(view)}</span>
        <span className="engine-pill__chevron" aria-hidden="true">
          <IconChevronRight />
        </span>
      </button>

      <p className="hero-copy">{s.subtitle}</p>

      {defaultMicrophone && (
        <p className="ready-mic-pill" title={defaultMicrophone}>
          <span aria-hidden="true">
            <IconMic />
          </span>
          <span>{s.activeMicLabel(defaultMicrophone)}</span>
        </p>
      )}

      {!readyForAsr && (
        <p className="ready-hint">
          {s.setupHintPrefix}
          <button
            type="button"
            className="inline-link"
            onClick={onOpenSettings}
          >
            {s.setupHintLink}
          </button>
          .
        </p>
      )}

      <div className="actions">
        <button
          type="button"
          className="btn btn--primary btn--with-icon"
          onClick={onStart}
          disabled={pending}
        >
          <span className="btn__icon btn__icon--rec" aria-hidden="true">
            <IconRecordDot />
          </span>
          <span>{s.startRecording}</span>
        </button>
        {onImportAudio && (
          <button
            type="button"
            className="btn btn--ghost btn--with-icon"
            onClick={onImportAudio}
            disabled={pending}
          >
            <span className="btn__icon" aria-hidden="true">
              <IconUpload />
            </span>
            <span>{s.importAudio}</span>
          </button>
        )}
        <button
          type="button"
          className="btn btn--ghost btn--with-icon"
          onClick={onOpenSettings}
        >
          <span className="btn__icon" aria-hidden="true">
            <IconSettings />
          </span>
          <span>{s.settings}</span>
        </button>
      </div>

      {calendarEnabled && meetings.length > 0 && (
        <div className="upcoming-meetings" aria-label={s.upcomingTitle}>
          <div className="upcoming-meetings__head">
            <h2 className="upcoming-meetings__heading">{s.upcomingTitle}</h2>
            <button
              type="button"
              className="btn btn--ghost btn--compact upcoming-meetings__refresh"
              aria-label={s.refreshMeetings}
              title={s.refreshMeetings}
              disabled={refreshingMeetings}
              onClick={() => void loadMeetings(true)}
            >
              <IconRefresh />
            </button>
          </div>
          <ul className="upcoming-meetings__list">
            {meetings.map((meeting) => {
              const briefOpen = expandedBriefUid === meeting.uid;
              return (
                <li key={`${meeting.uid}-${meeting.start_ms}`} className="upcoming-card">
                  <div className="upcoming-card__row">
                    <div className="upcoming-card__meta">
                      <strong className="upcoming-card__title">{meeting.title}</strong>
                      <span className="upcoming-card__sub">
                        {formatCountdown(meeting.start_ms)}
                        {meeting.attendees.length > 0
                          ? ` · ${meeting.attendees
                              .slice(0, 3)
                              .map((a) => a.name)
                              .join(", ")}`
                          : ""}
                      </span>
                    </div>
                    <div className="upcoming-card__actions">
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={generatingUids.has(meeting.uid)}
                        onClick={() => handleToggleBrief(meeting)}
                      >
                        <IconSparkles />
                        <span>
                          {briefOpen ? s.upcomingHideBriefBtn : s.upcomingBriefBtn}
                        </span>
                      </button>
                      <button
                        type="button"
                        className="btn btn--primary btn--compact"
                        disabled={pending}
                        onClick={() => {
                          void Promise.resolve(startRecordingForMeeting(meeting)).catch(
                            (err) => {
                              onNotify?.(
                                err instanceof Error ? err.message : String(err),
                                true,
                              );
                            },
                          );
                        }}
                      >
                        <span>{s.upcomingRecordBtn}</span>
                      </button>
                    </div>
                  </div>
                  {briefOpen && meeting.brief_markdown && (
                    <div className="upcoming-card__brief analysis-md-body">
                      <MarkdownView
                        markdown={meeting.brief_markdown}
                        sectionIdPrefix="brief"
                      />
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {onOpenOnboarding && (
        <button
          type="button"
          className="inline-link ready-wizard-btn"
          onClick={onOpenOnboarding}
        >
          <span>{s.setupWizard}</span>
        </button>
      )}
    </section>
  );
}
