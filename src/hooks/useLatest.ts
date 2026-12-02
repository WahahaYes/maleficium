import { useLayoutEffect, useRef, type RefObject } from 'react';

// A ref that holds the value from the latest committed render, for listeners
// and async code that must not close over stale state. Read it in handlers
// and effects, never while rendering.
export function useLatest<T>(value: T): RefObject<T> {
  const ref = useRef(value);
  useLayoutEffect(() => {
    ref.current = value;
  });
  return ref;
}
