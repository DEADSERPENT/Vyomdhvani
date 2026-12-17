import { useEffect } from "react";

/**
 * Free GPU resources (geometries, textures) when they are replaced or the scene goes away. A resource made in `useMemo` and
 * handed to react-three-fiber as a `primitive` is not freed by it, so every change would leave the old copy on the GPU.
 */
export function useDispose(...objects: { dispose(): void }[]) {
  useEffect(() => () => objects.forEach((o) => o.dispose()), objects);
}
