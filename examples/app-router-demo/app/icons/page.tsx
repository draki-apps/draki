import {
  twMerge } from "tailwind-merge";
import {
  batch,
  useUiState,
} from "@draki/core";
import { Motion } from "@draki/motion";
import { Button,
  Column,
  Container,
  Row,
  Text,
} from "@draki/core";
import {
  FiCompass,
  FiCpu,
  FiGrid,
  FiHome,
  FiLayers,
  FiLoader,
  FiShield,
  FiTerminal,
} from "react-icons/fi";
import {
  LuCode,
  LuFlame,
  LuGauge,
  LuPalette,
  LuRocket,
  LuSparkles,
} from "react-icons/lu";
import {
  HiOutlineBeaker,
  HiOutlineBolt,
  HiOutlineCube,
  HiOutlineGlobeAlt,
  HiOutlineHeart,
  HiOutlineStar,
} from "react-icons/hi2";
import {
  FaBolt,
  FaCompass,
  FaGithub,
  FaReact,
  FaRust,
  FaWandMagicSparkles,
} from "react-icons/fa6";
import { mono } from "@/app/fonts";
import { Panel } from "@/components/ui/panel";

export default function IconsShowcasePage() {
  const [selectedIcon, setSelectedIcon] = useUiState(
    "FiCompass (Feather)",
    "selectedIcon",
  );
  const [clicks, setClicks] = useUiState(0, "clicks");

  return (
    <Column class="gap-4 w-full">
      <Motion
        initial={{ y: 12, scale: 0.98 }}
        animate={{ y: 0, scale: 1 }}
        transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
      >
        <Panel tone="neutral" className="p-5 w-full">
          <Row class="gap-2 items-center">
            <FiGrid className="size-5 text-indigo-600 dark:text-indigo-400" />
            <Text class="text-xl font-bold text-neutral-900 dark:text-white transition-colors duration-200">
              React-Icons Vector Showcase
            </Text>
          </Row>
          <Text
            class={twMerge(
              mono.className,
              "text-xs text-neutral-600 dark:text-neutral-400",
            )}
          >
            Route: /icons — compile-time SVG tree-shaking &amp; deduplication into native Iced Svg handles
          </Text>
          <Text
            style={{ fontFamily: mono }}
            class="text-xs text-emerald-600 dark:text-emerald-400"
          >
            Selected pack: {selectedIcon} (interactions: {clicks})
          </Text>
        </Panel>
      </Motion>

      {/* 1. Multi-pack grid */}
      <Row class="gap-4 w-full">
        <Panel tone="elevated" className="p-4 w-full">
          <Row class="gap-2 items-center">
            <Text class="text-sm font-bold text-slate-900 dark:text-white">
              Feather (react-icons/fi)
            </Text>
            <Button
              class="px-2 py-1 rounded-md bg-blue-600 hover:bg-blue-500 text-white text-xs"
              onClick={batch(setClicks.inc(), setSelectedIcon("Feather Icons (react-icons/fi)"))}
            >
              Inspect
            </Button>
          </Row>
          <Row class="gap-4 items-center">
            <FiHome className="size-6 text-blue-600 dark:text-blue-400 transition-colors duration-200" />
            <FiCompass className="size-6 text-emerald-600 dark:text-emerald-400 transition-colors duration-200" />
            <FiCpu className="size-6 text-amber-600 dark:text-amber-400 transition-colors duration-200" />
            <FiLayers className="size-6 text-indigo-600 dark:text-indigo-400 transition-colors duration-200" />
            <FiTerminal className="size-6 text-slate-700 dark:text-slate-300 transition-colors duration-200" />
            <FiShield className="size-6 text-red-600 dark:text-red-400 transition-colors duration-200" />
          </Row>
        </Panel>

        <Panel tone="elevated" className="p-4 w-full">
          <Row class="gap-2 items-center">
            <Text class="text-sm font-bold text-slate-900 dark:text-white">
              Lucide (react-icons/lu)
            </Text>
            <Button
              class="px-2 py-1 rounded-md bg-emerald-600 hover:bg-emerald-500 text-white text-xs"
              onClick={batch(setClicks.inc(), setSelectedIcon("Lucide Icons (react-icons/lu)"))}
            >
              Inspect
            </Button>
          </Row>
          <Row class="gap-4 items-center">
            <LuSparkles className="size-6 text-amber-500 dark:text-amber-300 transition-colors duration-200" />
            <LuRocket className="size-6 text-blue-600 dark:text-blue-400 transition-colors duration-200" />
            <LuPalette className="size-6 text-indigo-600 dark:text-indigo-400 transition-colors duration-200" />
            <LuCode className="size-6 text-emerald-600 dark:text-emerald-400 transition-colors duration-200" />
            <LuFlame className="size-6 text-red-600 dark:text-red-400 transition-colors duration-200" />
            <LuGauge className="size-6 text-slate-700 dark:text-slate-300 transition-colors duration-200" />
          </Row>
        </Panel>
      </Row>

      <Row class="gap-4 w-full">
        <Panel tone="elevated" className="p-4 w-full">
          <Row class="gap-2 items-center">
            <Text class="text-sm font-bold text-slate-900 dark:text-white">
              Heroicons v2 (react-icons/hi2)
            </Text>
            <Button
              class="px-2 py-1 rounded-md bg-amber-600 hover:bg-amber-500 text-white text-xs"
              onClick={batch(setClicks.inc(), setSelectedIcon("Heroicons v2 (react-icons/hi2)"))}
            >
              Inspect
            </Button>
          </Row>
          <Row class="gap-4 items-center">
            <HiOutlineBolt className="size-6 text-amber-600 dark:text-amber-400 transition-colors duration-200" />
            <HiOutlineCube className="size-6 text-blue-600 dark:text-blue-400 transition-colors duration-200" />
            <HiOutlineBeaker className="size-6 text-emerald-600 dark:text-emerald-400 transition-colors duration-200" />
            <HiOutlineGlobeAlt className="size-6 text-indigo-600 dark:text-indigo-400 transition-colors duration-200" />
            <HiOutlineHeart className="size-6 text-red-600 dark:text-red-400 transition-colors duration-200" />
            <HiOutlineStar className="size-6 text-amber-500 dark:text-amber-300 transition-colors duration-200" />
          </Row>
        </Panel>

        <Panel tone="elevated" className="p-4 w-full">
          <Row class="gap-2 items-center">
            <Text class="text-sm font-bold text-slate-900 dark:text-white">
              Font Awesome 6 (react-icons/fa6)
            </Text>
            <Button
              class="px-2 py-1 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white text-xs"
              onClick={batch(setClicks.inc(), setSelectedIcon("Font Awesome 6 (react-icons/fa6)"))}
            >
              Inspect
            </Button>
          </Row>
          <Row class="gap-4 items-center">
            <FaRust className="size-6 text-amber-700 dark:text-amber-400 transition-colors duration-200" />
            <FaReact className="size-6 text-blue-500 dark:text-blue-300 animate-spin" />
            <FaGithub className="size-6 text-neutral-900 dark:text-white transition-colors duration-200" />
            <FaBolt className="size-6 text-amber-500 dark:text-amber-300 transition-colors duration-200" />
            <FaWandMagicSparkles className="size-6 text-indigo-600 dark:text-indigo-400 transition-colors duration-200" />
            <FaCompass className="size-6 text-emerald-600 dark:text-emerald-400 transition-colors duration-200" />
          </Row>
        </Panel>
      </Row>

      {/* 2. Vector Sizing & Interactive Animated Icons */}
      <Panel tone="neutral" className="p-4 w-full">
        <Text class="text-sm font-bold text-neutral-900 dark:text-white">
          Vector Scaling (size-4 .. size-10) &amp; Spring Icon Buttons
        </Text>
        <Row class="gap-5 items-center">
          <LuRocket className="size-4 text-blue-600 dark:text-blue-400" />
          <LuRocket className="size-6 text-blue-600 dark:text-blue-400" />
          <LuRocket className="size-8 text-blue-600 dark:text-blue-400" />
          <LuRocket className="size-10 text-blue-600 dark:text-blue-400" />

          <Container class="px-3 py-2 rounded-md bg-neutral-100 border border-neutral-200 dark:bg-neutral-800 dark:border-neutral-700">
            <Row class="gap-3 items-center">
              <Motion
                whileHover={{ scale: 1.2, y: -2 }}
                whileTap={{ scale: 0.9 }}
                transition={{ type: "spring", stiffness: 400, damping: 18 }}
              >
                <Button
                  class="p-2 rounded-md bg-blue-600 hover:bg-blue-500 text-white"
                  onClick={batch(setClicks.inc(), setSelectedIcon("Lucide Icons (react-icons/lu)"))}
                >
                  <LuSparkles className="size-5 text-white" />
                </Button>
              </Motion>
              <FiLoader className="size-5 text-emerald-600 dark:text-emerald-400 animate-spin" />
              <HiOutlineHeart className="size-5 text-red-500 animate-pulse" />
            </Row>
          </Container>
        </Row>
      </Panel>
    </Column>
  );
}
