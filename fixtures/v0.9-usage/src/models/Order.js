const mongoose = require('mongoose');

const Order = mongoose.model('Order', new mongoose.Schema({
  id: {type: String},
  status: {type: String},
}));

module.exports = Order;
