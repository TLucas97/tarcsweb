import { useEffect, useRef } from 'react';
import { OPEN_MODE_LABEL } from '../../server/protocol.ts';
import { EngineIcon } from './bits.tsx';
import { useSetup } from './setup.ts';
import { unpark } from './socket.ts';

// Shown in a browser page once another view engine opened; reuses the closed-app screen's look.
export function EngineAway() {
  const mode = useSetup((s) => s.engineAway);
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (mode) dialog.current?.showModal();
  }, [mode]);
  if (!mode) return null;
  return (
    <dialog ref={dialog} className="stopped" aria-labelledby="engine-away-t" onCancel={(e) => e.preventDefault()}>
      <EngineIcon />
      <h1 id="engine-away-t">Opened in {OPEN_MODE_LABEL[mode]}</h1>
      <p>You can close this tab.</p>
      <button type="button" className="set-btn" onClick={() => { useSetup.setState({ engineAway: null }); unpark(); }}>Keep using this tab</button>
    </dialog>
  );
}
