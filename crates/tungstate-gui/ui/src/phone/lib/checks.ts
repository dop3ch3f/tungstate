// How Free up checks each copy before an original goes. Shared by Free up's
// own sheet and Settings, so both say the same thing about the cost.

import type { CheckLevel } from "../../engine/types";

export const CHECKS: { id: CheckLevel; label: string; says: string }[] = [
  { id: "readback", label: "Read back", says: "Reads each copy back from the connection. Slower, and the only check that proves the bytes there are right." },
  { id: "size", label: "Size only", says: "Only compares sizes. Faster, but a copy damaged on the way would not be caught." },
];
