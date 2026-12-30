import type { ComponentChildren, RefObject } from "preact";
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
  readonly dashed?: boolean;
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
      {paints.map(({ shape, fill = "none", line = "none", width = 1.8, dashed = false }, index) => (
        <polygon
          key={index}
          points={points(shape(size.width, size.height))}
          fill={fill}
          stroke={line}
          stroke-width={width}
          stroke-dasharray={dashed ? "8 6" : undefined}
        />
      ))}
    </svg>
  );
}

interface PlateProps {
  readonly class?: string;
  readonly paints: readonly Paint[];
  readonly children: ComponentChildren;
}

export function Plate({ class: name = "", paints, children }: PlateProps) {
  const [ref, size] = useSize<HTMLSpanElement>();
  return (
    <span ref={ref} class={`plate ${name}`}>
      <Shapes size={size} paints={paints} />
      <span class="plate-text">{children}</span>
    </span>
  );
}

export function Slant({ children }: { readonly children: ComponentChildren }) {
  return <span class="slant">{children}</span>;
}
