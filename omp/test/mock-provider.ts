// Test only: registers the fake OpenAI-compatible model served by coop-ext.ts (COOP_TEST_MOCK_URL) in omp or pi.
export default function mockProvider(pi: { registerProvider(name: string, config: object): void }) {
	pi.registerProvider("mock", {
		baseUrl: process.env.COOP_TEST_MOCK_URL,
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
