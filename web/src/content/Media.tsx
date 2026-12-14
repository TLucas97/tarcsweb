import type { ContentRevisionView } from '../../../server/protocol.ts';
import { ToolImage } from '../LocalImage.tsx';
import { VideoPlayer } from '../browser/Video.tsx';
import { AudioMedia, audioName } from '../AudioMedia.tsx';

// One saved revision in the app's own players: the shared video player, the picture thumb (opens the viewer), the wave card.
export function RevisionMedia({ rev, title }: { rev: ContentRevisionView; title: string }) {
  if (rev.kind === 'video') return <VideoPlayer v={{ src: rev.url, path: rev.path, w: rev.width, h: rev.height, ms: rev.durationMs }} />;
  if (rev.kind === 'audio') return <AudioMedia src={rev.url} path={rev.path} />;
  return <span className="ct-pic"><ToolImage src={rev.url} alt={title || audioName(rev.path)} /></span>;
}
