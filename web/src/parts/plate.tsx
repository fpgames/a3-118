import type { RefObject } from "preact";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { points, type Shape } from "./shape.ts";

export interface Size {
  readonly width: number;
  readonly height: number;
}

export function useSize<T extends HTMLElement>(): readonly [RefObject<T | null>, Size | undefined] {
  const ref = useRef<T>(null);
  const [size, setSize] = useState<Size>();
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return undefined;
    const measure = (): void => {
      setSize({ width: element.offsetWidth, height: element.offsetHeight });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);
  return [ref, size];
}

export interface Paint {
  readonly shape: Shape;
  readonly fill?: string;
  readonly line?: string;
  readonly width?: number;
}

export function Shapes({
  size,
  paints,
}: {
  readonly size: Size | undefined;
  readonly paints: readonly Paint[];
}) {
  if (!size) return null;
  return (
    <svg class="shapes" aria-hidden="true">
      {paints.map(({ shape, fill = "none", line = "none", width = 1.8 }, index) => (
        <polygon
          key={index}
          points={points(shape(size.width, size.height))}
          fill={fill}
          stroke={line}
          stroke-width={width}
        />
      ))}
    </svg>
  );
}
