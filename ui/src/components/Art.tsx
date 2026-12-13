import { useState } from "react";
import { Disc3 } from "lucide-react";
import { artUrl } from "../lib/api";

/** Album art from the local thumbnail cache, or a quiet placeholder. */
export function Art({ hash, size, className }: { hash: string | null | undefined; size: number; className?: string }) {
  const [failed, setFailed] = useState<string | null>(null);
  const url = artUrl(hash, size);
  if (!url || failed === url) return <div className={"art art-empty " + (className ?? "")}><Disc3 className="icon" /></div>;
  return <img className={"art " + (className ?? "")} src={url} alt="" loading="lazy" decoding="async" draggable={false} onError={() => setFailed(url)} />;
}
