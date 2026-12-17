<script lang="ts">
	import { createEventDispatcher, onDestroy } from "svelte";
	import LayoutRow from "/src/components/layout/LayoutRow.svelte";
	import IconButton from "/src/components/widgets/buttons/IconButton.svelte";
	import Separator from "/src/components/widgets/labels/Separator.svelte";
	import { createSRgba8 } from "/src/utility-functions/colors";
	import type { SRGBA8 } from "/wrapper/pkg/graphite_wasm_wrapper";

	type PresetColor = "Black" | "White" | "Red" | "Yellow" | "Green" | "Cyan" | "Blue" | "Magenta";

	const PURE_COLORS: Record<PresetColor, [number, number, number]> = {
		Black: [0, 0, 0],
		White: [255, 255, 255],
		Red: [255, 0, 0],
		Yellow: [255, 255, 0],
		Green: [0, 255, 0],
		Cyan: [0, 255, 255],
		Blue: [0, 0, 255],
		Magenta: [255, 0, 255],
	};
	const PURE_COLORS_GRAYABLE: [PresetColor, string, string][] = [
		["Red", "#ff0000", "#4c4c4c"],
		["Yellow", "#ffff00", "#e3e3e3"],
		["Green", "#00ff00", "#969696"],
		["Cyan", "#00ffff", "#b2b2b2"],
		["Blue", "#0000ff", "#1c1c1c"],
		["Magenta", "#ff00ff", "#696969"],
	];

	const dispatch = createEventDispatcher<{
		preset: SRGBA8 | "None";
		eyedropperColorCode: string;
		setSampleMode: SampleMode;
		sampleCanvas: { position: [number, number] };
	}>();

	type SampleMode = "Composite" | "Top" | "Opaque";
	export let sampleMode: SampleMode = "Composite";
	export let disabled = false;
	export let showNoneOption = false;

	function pickPreset(preset: PresetColor | "None") {
		if (disabled) return;
		dispatch("preset", preset === "None" ? "None" : createSRgba8(...PURE_COLORS[preset], 255));
	}

	$: top = sampleMode !== "Composite";
	$: opaque = sampleMode === "Opaque";
	let capture: AbortController | undefined;

	function endSample() {
		if (!capture) return;
		capture.abort();
		capture = undefined;
		document.body.classList.remove("sampling-canvas");
	}
	onDestroy(endSample);

	function sampleCanvas() {
		const viewport = document.querySelector("[data-viewport-container]");
		if (!viewport || disabled || capture) return;
		// Keep the popover mounted so its callbacks and desktop input routing stay active.
		capture = new AbortController();
		const options = { capture: true, signal: capture.signal };
		document.body.classList.add("sampling-canvas");
		function consume(event: Event) {
			event.preventDefault();
			event.stopImmediatePropagation();
		}
		window.addEventListener("blur", endSample, { signal: capture.signal });
		// FloatingMenu normally closes on pointer movement away from the popover.
		window.addEventListener("pointermove", consume, options);
		window.addEventListener("wheel", consume, { ...options, passive: false });
		window.addEventListener("pointercancel", endSample, options);
		window.addEventListener("contextmenu", consume, options);
		window.addEventListener(
			"keydown",
			(event) => {
				consume(event);
				if (event.key === "Escape") endSample();
			},
			options,
		);
		window.addEventListener("pointerdown", consume, options);
		window.addEventListener(
			"pointerup",
			(event) => {
				consume(event);
				endSample();
				const { left, top: yOrigin, width, height } = viewport.getBoundingClientRect();
				const x = event.clientX - left;
				const y = event.clientY - yOrigin;
				if (event.button === 0 && x >= 0 && y >= 0 && x < width && y < height) dispatch("sampleCanvas", { position: [x, y] });
			},
			options,
		);
	}

	function eyedropperSupported(): boolean {
		// TODO: Implement support in the desktop app for OS-level color picking
		if (import.meta.env.MODE === "native") return false;

		return window.EyeDropper !== undefined;
	}

	async function activateEyedropperSample() {
		if (!eyedropperSupported()) return;

		try {
			const result = await new EyeDropper().open();
			dispatch("eyedropperColorCode", result.sRGBHex);
		} catch {
			// Do nothing
		}
	}
</script>

<div class="preset-stack">
	<div class="canvas-sampler">
		<IconButton icon="Eyedropper" size={24} {disabled} action={sampleCanvas} tooltipLabel="Pick from canvas" tooltipDescription="Click the canvas to sample. Press Escape to cancel." />
		<div class="sample-options">
			<label data-tooltip-label="Use the top object's solid paint with its opacity">
				<input type="checkbox" {disabled} checked={top} on:change={(event) => dispatch("setSampleMode", event.currentTarget.checked ? "Top" : "Composite")} />
				Grab top object
			</label>
			<label data-tooltip-label="Use the top object's original color at full opacity">
				<input type="checkbox" {disabled} checked={opaque} on:change={(event) => dispatch("setSampleMode", event.currentTarget.checked ? "Opaque" : "Top")} />
				Ignore transparency
			</label>
		</div>
	</div>
	<LayoutRow class="color-presets-input" classes={{ disabled }}>
		{#if showNoneOption}
			<button class="preset-color none" {disabled} on:click={() => pickPreset("None")} data-tooltip-label="Set to No Color" data-tooltip-description={disabled ? "Disabled (read-only)." : ""}
			></button>
			<Separator style="Related" />
		{/if}
		<button class="preset-color black" {disabled} on:click={() => pickPreset("Black")} data-tooltip-label="Set to Black" data-tooltip-description={disabled ? "Disabled (read-only)." : ""}
		></button>
		<Separator style="Related" />
		<button class="preset-color white" {disabled} on:click={() => pickPreset("White")} data-tooltip-label="Set to White" data-tooltip-description={disabled ? "Disabled (read-only)." : ""}
		></button>
		<Separator style="Related" />
		<button class="preset-color pure" {disabled}>
			{#each PURE_COLORS_GRAYABLE as [preset, color, gray]}
				<div
					on:click={() => pickPreset(preset)}
					style:--pure-color={color}
					style:--pure-color-gray={gray}
					data-tooltip-label={`Set to ${preset}`}
					data-tooltip-description={disabled ? "Disabled (read-only)." : ""}
				></div>
			{/each}
		</button>
		{#if eyedropperSupported()}
			<Separator style="Related" />
			<IconButton icon="Eyedropper" size={24} {disabled} action={activateEyedropperSample} tooltipLabel="Pick from screen" tooltipDescription="Use the browser’s screen eyedropper." />
		{/if}
	</LayoutRow>
</div>

<style lang="scss">
	:global(body.sampling-canvas .floating-menu.color-picker) {
		opacity: 0;
		pointer-events: none;
	}
	:global(body.sampling-canvas *) {
		cursor: crosshair !important;
	}
	.preset-stack {
		width: 100%;
	}
	.canvas-sampler {
		display: flex;
		align-items: center;
		gap: 8px;
		margin: 4px 0 8px;
	}
	.sample-options label {
		display: flex;
		align-items: center;
		gap: 6px;
		line-height: 20px;
		white-space: nowrap;
		font-size: 12px;
		input {
			appearance: auto;
			margin: 0;
			width: 13px;
			height: 13px;
		}
	}

	.color-presets-input {
		flex: 0 0 auto;
		width: 100%;

		.preset-color {
			border: none;
			margin: 0;
			padding: 0;
			border-radius: 2px;
			height: 24px;
			flex: 1 1 100%;

			&.none {
				background: var(--color-none);
				background-repeat: var(--color-none-repeat);
				background-position: var(--color-none-position);
				background-size: var(--color-none-size-24px);
				background-image: var(--color-none-image-24px);

				&,
				& ~ .black,
				& ~ .white {
					width: 48px;
				}
			}

			&.black {
				background: black;
			}

			&.white {
				background: white;
			}

			&.pure {
				width: 24px;
				font-size: 0;
				overflow: hidden;
				flex: 0 0 auto;

				div {
					display: inline-block;
					width: calc(100% / 3);
					height: 50%;
					// For the least jarring luminance conversion, these colors are derived by placing a black layer with the "desaturate" blend mode over the colors.
					// We don't use the CSS `filter: grayscale(1);` property because it produces overly dark tones for bright colors with a noticeable jump on hover.
					background: var(--pure-color-gray);
					transition: background-color 0.1s;
				}

				&:hover div {
					background: var(--pure-color);
				}
			}
		}

		&.disabled {
			.preset-color {
				transition: opacity 0.1s;

				&:hover {
					opacity: 0.5;
				}
			}

			.preset-color.pure:hover div {
				background: var(--pure-color-gray);
			}
		}
	}
</style>
