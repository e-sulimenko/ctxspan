const OrderService = require('../../services/order');

module.exports = {
  orders: {
    type: SomeOrderType,
    async resolve(parent, args, context) {
      const service = new OrderService();

      return service.getById(args.id);
    },
  },
  directOrder: async () => new OrderService(),
};
