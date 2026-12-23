import { Button } from "@kb.ui/react";
import { ProjectLibrary, type ProjectLibraryProps } from "./ProjectLibrary";

export interface LibraryHomeProps extends ProjectLibraryProps {
  /** Title of the project still open behind the library, if any. */
  readonly openTitle?: string;
  readonly onBack: () => void;
}

export function LibraryHome({ openTitle, onBack, ...library }: LibraryHomeProps) {
  return (
    <main className="lib-home crt-arrive" aria-labelledby="library-heading">
      <div className="lib-home-column">
        {openTitle && (
          <div>
            <Button variant="ghost" size="sm" onClick={onBack}>
              Back to {openTitle}
            </Button>
          </div>
        )}
        <h2 id="library-heading" className="crt-voice-names">
          {openTitle ? "Library" : "Open a game to start"}
        </h2>
        <ProjectLibrary {...library} />
      </div>
    </main>
  );
}
