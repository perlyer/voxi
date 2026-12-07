import type { ReactNode } from "react";

import { IconClose } from "./icons";

export type ToastTone = "success" | "error";

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastProps {
  tone: ToastTone;
  message: string;
  action?: ToastAction;
  role?: "status" | "alert";
  onClose?: () => void;
  closeLabel?: string;
}

export function Toast({
  tone,
  message,
  action,
  role,
  onClose,
  closeLabel = "Close",
}: ToastProps) {
  const resolvedRole = role ?? (tone === "success" ? "status" : "alert");
  return (
    <div className={`toast toast--${tone}`} role={resolvedRole}>
      <p className="toast__message">{message}</p>
      {action !== undefined && (
        <button type="button" className="toast__action" onClick={action.onClick}>
          {action.label}
        </button>
      )}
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
  return <div className="toast-host">{children}</div>;
}
