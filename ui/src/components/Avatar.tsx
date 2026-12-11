import type { CSSProperties } from 'react';
import { avatarHue, initialsOf } from '../format.ts';

/** A stable coloured tile per app so rows are recognisable at a glance. Decorative. */
export function Avatar({ name, large = false }: { name: string; large?: boolean }) {
  const style = { '--h': avatarHue(name) } as CSSProperties;
  return (
    <span className={large ? 'avatar lg' : 'avatar'} style={style} aria-hidden="true">
      {initialsOf(name)}
    </span>
  );
}
