import React from 'react';

interface IconProps {
  size?: number;
  className?: string;
}

const baseProps = (size: number): React.SVGProps<SVGSVGElement> => ({
  width: size,
  height: size,
  viewBox: '0 0 24 24',
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth: 1.8,
  strokeLinecap: 'round',
  strokeLinejoin: 'round',
  'aria-hidden': true,
});

export const MusicIcon: React.FC<IconProps> = ({ size = 15, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M9 18V5l12-2v13" />
    <circle cx="6" cy="18" r="3" />
    <circle cx="18" cy="16" r="3" />
  </svg>
);

export const GlobeIcon: React.FC<IconProps> = ({ size = 15, className }) => (
  <svg {...baseProps(size)} className={className}>
    <circle cx="12" cy="12" r="9.5" />
    <path d="M2.5 12h19" />
    <path d="M12 2.5a14 14 0 0 1 0 19 14 14 0 0 1 0-19" />
  </svg>
);

export const BellIcon: React.FC<IconProps> = ({ size = 15, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M6.5 9a5.5 5.5 0 0 1 11 0c0 6 2.5 8 2.5 8H4s2.5-2 2.5-8" />
    <path d="M10.2 20.5a2 2 0 0 0 3.6 0" />
  </svg>
);

export const WidgetsIcon: React.FC<IconProps> = ({ size = 15, className }) => (
  <svg {...baseProps(size)} className={className}>
    <rect x="3.5" y="3.5" width="7" height="7" rx="1.6" />
    <rect x="13.5" y="3.5" width="7" height="7" rx="1.6" />
    <rect x="3.5" y="13.5" width="7" height="7" rx="1.6" />
    <rect x="13.5" y="13.5" width="7" height="7" rx="1.6" />
  </svg>
);

export const FolderIcon: React.FC<IconProps> = ({ size = 15, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M3 6.5a2 2 0 0 1 2-2h4.2l2 2.3H19a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6.5Z" />
  </svg>
);

export const ClipboardIcon: React.FC<IconProps> = ({ size = 15, className }) => (
  <svg {...baseProps(size)} className={className}>
    <rect x="8.5" y="2.5" width="7" height="3.5" rx="1" />
    <path d="M8.5 4.5H6.5A2 2 0 0 0 4.5 6.5V19A2 2 0 0 0 6.5 21H17.5A2 2 0 0 0 19.5 19V6.5A2 2 0 0 0 17.5 4.5H15.5" />
  </svg>
);

export const SlidersIcon: React.FC<IconProps> = ({ size = 15, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M4 6h16M4 12h16M4 18h16" />
    <circle cx="9" cy="6" r="2" fill="currentColor" stroke="none" />
    <circle cx="15" cy="12" r="2" fill="currentColor" stroke="none" />
    <circle cx="10" cy="18" r="2" fill="currentColor" stroke="none" />
  </svg>
);

export const LauncherIcon: React.FC<IconProps> = ({ size = 15, className }) => (
  <svg {...baseProps(size)} className={className}>
    <circle cx="6" cy="6" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="12" cy="6" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="18" cy="6" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="6" cy="12" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="12" cy="12" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="18" cy="12" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="6" cy="18" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="12" cy="18" r="1.4" fill="currentColor" stroke="none" />
    <circle cx="18" cy="18" r="1.4" fill="currentColor" stroke="none" />
  </svg>
);

export const MicIcon: React.FC<IconProps & { muted?: boolean }> = ({ size = 15, muted, className }) => (
  <svg {...baseProps(size)} className={className}>
    <rect x="9" y="2.5" width="6" height="10" rx="3" />
    <path d="M5.5 10.5a6.5 6.5 0 0 0 13 0" />
    <path d="M12 17v4" />
    {muted && <path d="M3.5 3.5l17 17" />}
  </svg>
);

export const TerminalIcon: React.FC<IconProps> = ({ size = 15, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M5 7l5 5-5 5" />
    <path d="M12 17h7" />
  </svg>
);

export const GearIcon: React.FC<IconProps> = ({ size = 14, className }) => (
  <svg {...baseProps(size)} className={className}>
    <circle cx="12" cy="12" r="3" />
    <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z" />
  </svg>
);

export const ExternalLinkIcon: React.FC<IconProps> = ({ size = 12, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M14 4h6v6" />
    <path d="M10 14 20 4" />
    <path d="M18 13v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h5" />
  </svg>
);

export const PinIcon: React.FC<IconProps> = ({ size = 14, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M9 4h6l-1 5 2.5 2.5v1.5H7.5v-1.5L10 9 9 4Z" />
    <path d="M12 13v7" />
  </svg>
);

export const PaletteIcon: React.FC<IconProps> = ({ size = 14, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M12 3a9 9 0 1 0 0 18c1.2 0 2-.8 2-1.8 0-.6-.3-1.1-.3-1.7a1.7 1.7 0 0 1 1.7-1.7h1.9a4.7 4.7 0 0 0 4.7-4.7C22 6.8 17.5 3 12 3Z" />
    <circle cx="8" cy="10" r="1" fill="currentColor" stroke="none" />
    <circle cx="11.5" cy="7.5" r="1" fill="currentColor" stroke="none" />
    <circle cx="15.5" cy="9.5" r="1" fill="currentColor" stroke="none" />
  </svg>
);

export const VolumeIcon: React.FC<IconProps & { muted?: boolean }> = ({ size = 14, muted, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M11 5L6.5 8.8H3.5v6.4h3L11 19V5Z" />
    {muted ? (
      <path d="M15.5 9.5l5 5M20.5 9.5l-5 5" />
    ) : (
      <path d="M15.5 9.2a4.5 4.5 0 0 1 0 5.6M18.5 6.8a8 8 0 0 1 0 10.4" />
    )}
  </svg>
);

export const CloseIcon: React.FC<IconProps> = ({ size = 14, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M18 6L6 18M6 6l12 12" />
  </svg>
);

export const LyricsIcon: React.FC<IconProps> = ({ size = 14, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M5 4.5h14a2.5 2.5 0 0 1 2.5 2.5v7.5A2.5 2.5 0 0 1 19 17h-7.2L7 20.5v-3.5H5A2.5 2.5 0 0 1 2.5 14.5V7A2.5 2.5 0 0 1 5 4.5Z" />
    <circle cx="8.5" cy="10.8" r="1" fill="currentColor" stroke="none" />
    <circle cx="12" cy="10.8" r="1" fill="currentColor" stroke="none" />
    <circle cx="15.5" cy="10.8" r="1" fill="currentColor" stroke="none" />
  </svg>
);

export const WaterDropIcon: React.FC<IconProps> = ({ size = 13, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M12 3.2C9.2 7.2 6 10.6 6 14.2a6 6 0 0 0 12 0c0-3.6-3.2-7-6-11Z" />
  </svg>
);

export const ChevronUpIcon: React.FC<IconProps> = ({ size = 13, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="m6 14 6-6 6 6" />
  </svg>
);

export const ChevronDownIcon: React.FC<IconProps> = ({ size = 13, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="m6 10 6 6 6-6" />
  </svg>
);

export const EyeIcon: React.FC<IconProps & { off?: boolean }> = ({ size = 13, off, className }) => (
  <svg {...baseProps(size)} className={className}>
    <path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z" />
    <circle cx="12" cy="12" r="2.5" />
    {off && <path d="M4 4l16 16" />}
  </svg>
);
