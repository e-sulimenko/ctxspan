const {queryMixin} = require('../../helpers/crudSchemaMixins');
const OrderType = require('../types/OrderType');

module.exports = {
  ...queryMixin({
    type: OrderType,
    commonResolve: (parent, args, context) => context,
    extensions: {
      calcReport: {
        resolve() {
          return 1;
        },
      },
    },
  }),
};
