import type { ReactNode } from "react";
import { createPortal } from "react-dom";

import { IconClose } from "./icons";

export type ToastTone = "success" | "error";

export interface ToastProps {
  tone: ToastTone;
  message: string;
  role?: "status" | "alert";
  onClose?: () => void;
  closeLabel?: string;
}

export function Toast({
  tone,
  message,
  role,
  onClose,
  closeLabel = "Close",
}: ToastProps) {
  const resolvedRole = role ?? (tone === "success" ? "status" : "alert");
  return (
    <div className={`toast toast--${tone}`} role={resolvedRole}>
      <p className="toast__message">{message}</p>
      {onClose !== undefined && (
        <button
          type="button"
          className="toast__close"
          aria-label={closeLabel}
          onClick={onClose}
        >
          <IconClose />
        </button>
      )}
    </div>
  );
}

export function ToastHost({ children }: { children: ReactNode }) {
  const host = <div className="toast-host">{children}</div>;
  if (typeof document !== "undefined" && document.body) {
    return createPortal(host, document.body);
  }
  return host;
}
