import { useEffect, useState } from "react";

import { BrandMark } from "./BrandMark.js";
import { LoadingState } from "./Primitives.js";

/** Past this wait the database is most likely being upgraded, so say what to expect. */
export const SLOW_START_MS = 3_000;

export function BootScreen() {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setSlow(true), SLOW_START_MS);
    return () => clearTimeout(timer);
  }, []);
  return (
    <div className="boot-screen">
      <div className="boot-screen__mark" aria-hidden="true">
        <BrandMark />
      </div>
      <LoadingState
        label={slow ? "Still opening your history" : "Opening your history"}
      />
      {slow ? (
        <p className="boot-screen__note">
          After an update, a large history can take several minutes. Keep this
          window open.
        </p>
      ) : null}
    </div>
  );
}
