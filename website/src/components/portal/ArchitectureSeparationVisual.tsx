export default function ArchitectureSeparationVisual() {
  return (
    <div className="dk-surface overflow-hidden rounded-2xl p-4 sm:p-6">
      {/* Desktop Horizontal Unified SVG */}
      <svg
        viewBox="0 0 760 400"
        className="hidden w-full md:block"
        role="img"
        aria-label="Draki orthogonal dual-state architecture separating Rust business contracts from TSX view state"
      >
        <defs>
          <linearGradient id="dk-card-bg" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#181b25" />
            <stop offset="100%" stopColor="#101218" />
          </linearGradient>
        </defs>

        {/* Left Top: Rust Contract */}
        <rect
          x="18"
          y="24"
          width="235"
          height="148"
          rx="14"
          fill="url(#dk-card-bg)"
          stroke="rgba(16,185,129,0.42)"
          strokeWidth="1.25"
        />
        <text x="36" y="52" fill="#34d399" fontSize="11" fontFamily="JetBrains Mono Variable, monospace" fontWeight="600">
          RUST BUSINESS CONTRACT
        </text>
        <text x="36" y="76" fill="#f8f8fa" fontSize="15" fontWeight="600">
          state.data
        </text>
        <text x="36" y="100" fill="#9ea3b4" fontSize="12">
          #[draki_model] + #[draki_actions]
        </text>
        <text x="36" y="122" fill="#9ea3b4" fontSize="12">
          100% GUI-free · cargo test ready
        </text>
        <text x="36" y="148" fill="#6ee7b7" fontSize="11" fontFamily="JetBrains Mono Variable, monospace">
          Message::Data(Action)
        </text>

        {/* Left Bottom: TSX UI State */}
        <rect
          x="18"
          y="224"
          width="235"
          height="148"
          rx="14"
          fill="url(#dk-card-bg)"
          stroke="rgba(232,93,63,0.45)"
          strokeWidth="1.25"
        />
        <text x="36" y="252" fill="#ff967f" fontSize="11" fontFamily="JetBrains Mono Variable, monospace" fontWeight="600">
          TRANSIENT VIEW STATE
        </text>
        <text x="36" y="276" fill="#f8f8fa" fontSize="15" fontWeight="600">
          state.ui
        </text>
        <text x="36" y="300" fill="#9ea3b4" fontSize="12">
          useUiState · tabs · modal · drafts
        </text>
        <text x="36" y="322" fill="#9ea3b4" fontSize="12">
          Zero leakage into domain structs
        </text>
        <text x="36" y="348" fill="#ffb09c" fontSize="11" fontFamily="JetBrains Mono Variable, monospace">
          Message::Ui(UiMsg)
        </text>

        {/* Flow cables left -> center */}
        <path d="M253 98 C 296 98, 296 178, 336 178" stroke="rgba(16,185,129,0.7)" strokeWidth="2" fill="none" className="dk-flow-line" />
        <path d="M253 298 C 296 298, 296 222, 336 222" stroke="rgba(232,93,63,0.75)" strokeWidth="2" fill="none" className="dk-flow-line" />

        {/* Center: Atomic Batch + CSE Derived View */}
        <rect
          x="336"
          y="108"
          width="196"
          height="184"
          rx="16"
          fill="#151822"
          stroke="rgba(255,255,255,0.16)"
          strokeWidth="1.25"
        />
        <text x="434" y="138" textAnchor="middle" fill="#ff967f" fontSize="10.5" fontFamily="JetBrains Mono Variable, monospace" fontWeight="600">
          SINGLE-PASS VIEW()
        </text>
        <text x="434" y="164" textAnchor="middle" fill="#f8f8fa" fontSize="15" fontWeight="600">
          draki_ops + CSE
        </text>
        <rect x="356" y="182" width="156" height="32" rx="8" fill="#0d0e13" stroke="rgba(255,255,255,0.08)" />
        <text x="434" y="202" textAnchor="middle" fill="#d4d7e2" fontSize="11" fontFamily="JetBrains Mono Variable, monospace">
          let __c0 = filter(...)
        </text>
        <rect x="356" y="224" width="156" height="32" rx="8" fill="#0d0e13" stroke="rgba(255,255,255,0.08)" />
        <text x="434" y="244" textAnchor="middle" fill="#d4d7e2" fontSize="11" fontFamily="JetBrains Mono Variable, monospace">
          data-[active]: rules
        </text>
        <text x="434" y="278" textAnchor="middle" fill="#8e94a7" fontSize="11">
          Atomic Message::Batch
        </text>

        {/* Flow cable center -> right */}
        <path d="M532 200 L 584 200" stroke="#e85d3f" strokeWidth="2.2" fill="none" className="dk-flow-line" />
        <polygon points="586,200 578,195 578,205" fill="#e85d3f" />

        {/* Right: Native Targets */}
        <rect
          x="588"
          y="46"
          width="154"
          height="308"
          rx="16"
          fill="url(#dk-card-bg)"
          stroke="rgba(255,255,255,0.12)"
          strokeWidth="1.25"
        />
        <text x="665" y="76" textAnchor="middle" fill="#8e94a7" fontSize="10.5" fontFamily="JetBrains Mono Variable, monospace" fontWeight="600">
          PURE RUST TARGETS
        </text>

        {[
          { y: 98, title: 'GPUI 0.3', sub: 'Desktop + WASM', accent: '#e85d3f' },
          { y: 162, title: 'Iced 0.14', sub: 'Desktop + WASM', accent: '#0ea5e9' },
          { y: 226, title: 'Ratatui TUI', sub: 'Terminal Native', accent: '#10b981' },
          { y: 290, title: 'Web / DOM', sub: 'web-sys WASM', accent: '#f59e0b' },
        ].map((row) => (
          <g key={row.title}>
            <rect
              x="604"
              y={row.y}
              width="122"
              height="50"
              rx="10"
              fill="#0d0e13"
              stroke="rgba(255,255,255,0.08)"
            />
            <circle cx="620" cy={row.y + 19} r="4" fill={row.accent} />
            <text x="631" y={row.y + 23} fill="#f8f8fa" fontSize="12.5" fontWeight="600">
              {row.title}
            </text>
            <text x="616" y={row.y + 40} fill="#8e94a7" fontSize="10" fontFamily="JetBrains Mono Variable, monospace">
              {row.sub}
            </text>
          </g>
        ))}
      </svg>

      {/* Mobile Vertical SVG */}
      <svg
        viewBox="0 0 340 450"
        className="block w-full md:hidden"
        role="img"
        aria-label="Draki orthogonal dual-state flow"
      >
        <rect x="12" y="12" width="316" height="94" rx="12" fill="#141720" stroke="rgba(16,185,129,0.42)" />
        <text x="28" y="38" fill="#34d399" fontSize="10.5" fontFamily="JetBrains Mono Variable, monospace" fontWeight="600">
          RUST CONTRACT · state.data
        </text>
        <text x="28" y="62" fill="#f8f8fa" fontSize="14" fontWeight="600">
          #[draki_model] &amp; #[draki_actions]
        </text>
        <text x="28" y="84" fill="#9ea3b4" fontSize="12">
          Pure GUI-free Rust · Unit testable
        </text>

        <rect x="12" y="124" width="316" height="94" rx="12" fill="#141720" stroke="rgba(232,93,63,0.45)" />
        <text x="28" y="150" fill="#ff967f" fontSize="10.5" fontFamily="JetBrains Mono Variable, monospace" fontWeight="600">
          TSX UI STATE · state.ui
        </text>
        <text x="28" y="174" fill="#f8f8fa" fontSize="14" fontWeight="600">
          useUiState + batch() + data-*
        </text>
        <text x="28" y="196" fill="#9ea3b4" fontSize="12">
          Transient drafts, tabs &amp; layout drawers
        </text>

        <path d="M170 218 L 170 250" stroke="#e85d3f" strokeWidth="2" className="dk-flow-line" />

        <rect x="12" y="252" width="316" height="78" rx="12" fill="#161923" stroke="rgba(255,255,255,0.14)" />
        <text x="170" y="280" textAnchor="middle" fill="#f8f8fa" fontSize="14" fontWeight="600">
          Single-Pass view(&amp;self) · draki_ops CSE
        </text>
        <text x="170" y="304" textAnchor="middle" fill="#ff967f" fontSize="11" fontFamily="JetBrains Mono Variable, monospace">
          Compiled to src/generated/mod.rs
        </text>

        <path d="M170 330 L 170 362" stroke="#e85d3f" strokeWidth="2" className="dk-flow-line" />

        <rect x="12" y="364" width="316" height="74" rx="12" fill="#12141c" stroke="rgba(255,255,255,0.12)" />
        <text x="170" y="392" textAnchor="middle" fill="#f8f8fa" fontSize="13.5" fontWeight="600">
          GPUI 0.3 · Iced 0.14 · Ratatui · Web WASM
        </text>
        <text x="170" y="416" textAnchor="middle" fill="#8e94a7" fontSize="11" fontFamily="JetBrains Mono Variable, monospace">
          Zero JavaScript runtime shipped
        </text>
      </svg>
    </div>
  );
}
