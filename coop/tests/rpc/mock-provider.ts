// Test harness only: registers the fake OpenAI-compatible provider that e2e.ts serves, in omp or pi.
interface ProviderApi {
	registerProvider(name: string, config: object): void;
}

export default function mockProvider(pi: ProviderApi) {
	pi.registerProvider("mock", {
		baseUrl: `http://127.0.0.1:${process.env.COOP_MOCK_PORT}/v1`,
		apiKey: "mock-key",
		api: "openai-completions",
		models: [
			{
				id: "mock-1",
				name: "Mock 1",
				reasoning: false,
				input: ["text"],
				cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
				contextWindow: 128000,
				maxTokens: 1024,
			},
		],
	});
}
