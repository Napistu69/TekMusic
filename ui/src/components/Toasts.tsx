import { CircleAlert, Info } from "lucide-react";

export interface ToastMsg { id: number; text: string; tone: "info" | "error" }

export function Toasts({ items, onDismiss }: { items: ToastMsg[]; onDismiss(id: number): void }) {
  return (
    <div className="toasts" aria-live="polite">
      {items.map((t) => (
        <div key={t.id} className={"toast glass " + t.tone} onClick={() => onDismiss(t.id)}>
          {t.tone === "error" ? <CircleAlert className="icon" /> : <Info className="icon" />}<span>{t.text}</span>
        </div>
      ))}
    </div>
  );
}
