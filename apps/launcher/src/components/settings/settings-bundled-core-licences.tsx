import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { listAndroidLicences, readAndroidLicence } from "../../api/tauri-commands-systems";
import { licenceFiles } from "../../lib/licence-file-labels";
import { SettingsButton } from "./settings-button";

export function SettingsBundledCoreLicences() {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const files = useQuery({
    queryKey: ["android-licences"],
    queryFn: listAndroidLicences,
    select: licenceFiles,
    enabled: open,
  });
  const licence = useQuery({
    queryKey: ["android-licence", name],
    queryFn: () => readAndroidLicence(name),
    enabled: !!name,
  });

  if (!open) {
    return <SettingsButton onClick={() => setOpen(true)}>Open-source licences</SettingsButton>;
  }

  const current = name ? licence : files;
  return (
    <section className="flex min-w-0 flex-col gap-2">
      <div className="flex items-center gap-3">
        <SettingsButton onClick={() => name ? setName("") : setOpen(false)}>Back</SettingsButton>
        <strong className="min-w-0 break-words">
          {files.data?.find(file => file.name === name)?.label ?? "Open-source licences"}
        </strong>
      </div>
      {current.isPending ? <p>Loading…</p> : current.isError ? (
        <p role="alert">Could not read packaged licences.</p>
      ) : name ? (
        <pre tabIndex={0} className="m-0 max-h-[50dvh] overflow-auto whitespace-pre-wrap break-words text-sm">
          {licence.data}
        </pre>
      ) : (
        <div className="flex max-h-[50dvh] flex-col gap-2 overflow-auto">
          {files.data?.map(file => (
            <SettingsButton key={file.name} className="h-auto! shrink-0 py-2 break-words"
              onClick={() => setName(file.name)}>
              {file.label}
            </SettingsButton>
          ))}
        </div>
      )}
    </section>
  );
}
